package it.polito.wa2.catalogue.sessions.application

import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.sessions.application.ports.InventoryProvisioningPort
import it.polito.wa2.catalogue.sessions.application.ports.OutboxStatus
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxPort
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxTask
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningRejectedException
import it.polito.wa2.catalogue.sessions.application.ports.SessionPort
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionId
import org.slf4j.LoggerFactory
import org.slf4j.MDC
import org.springframework.stereotype.Service
import org.springframework.transaction.PlatformTransactionManager
import org.springframework.transaction.support.TransactionTemplate

/**
 * Application service executing session inventory provisioning tasks from the outbox.
 * Remains completely decoupled from scheduling or transport triggers so it can be invoked
 * deterministically in tests or from any background runner.
 *
 * Every database step is its own short transaction; the call to Inventory & Orders runs between them,
 * never inside one (L15, L19). Transactions are programmatic because the steps are internal calls,
 * which @Transactional would silently skip (self-invocation trap).
 */
@Service
class SessionProvisioningService(
    private val sessionPort: SessionPort,
    private val seatingPlanPort: SeatingPlanPort,
    private val outboxPort: ProvisioningOutboxPort,
    private val inventoryProvisioningPort: InventoryProvisioningPort,
    transactionManager: PlatformTransactionManager,
    properties: CatalogueProperties,
) {
    private val logger = LoggerFactory.getLogger(SessionProvisioningService::class.java)
    private val maxAttempts = properties.provisioningWorker.maxAttempts
    private val writeTx = TransactionTemplate(transactionManager)
    private val readTx = TransactionTemplate(transactionManager).apply { isReadOnly = true }

    /**
     * Drains all currently due outbox tasks until the queue has no ready items.
     */
    fun processPendingTasks() {
        while (true) {
            val task = writeTx.execute { outboxPort.claimNextPending() } ?: break
            processSingleTask(task)
        }
    }

    /**
     * Processes a single claimed outbox task by performing the remote HTTP call outside
     * any open database transaction and committing either `READY` or retry/failure state.
     */
    fun processSingleTask(task: ProvisioningOutboxTask) {
        val sessionId = task.sessionId
        // The correlation id of the publication request, restored for the logs of this attempt and
        // forwarded on the outbound call (L25, L28); tasks enqueued without one use the outbox id.
        // The id already on the thread (the one of the scheduled run) is put back once the task is over.
        val previousRequestId = MDC.get(REQUEST_ID_MDC_KEY)
        MDC.put(REQUEST_ID_MDC_KEY, task.correlationId ?: task.outboxId)
        // Attempts already recorded on the task, plus this one
        val attempt = task.attemptCount + 1
        // Whether the call to Inventory & Orders was made: a failure before it is not a failure of Inventory
        var calledInventory = false
        try {
            val (session, seats) =
                readTx.execute { loadConfiguration(task) }
                    ?: error("Missing configuration for outbox '${task.outboxId}'")

            // Remote I/O runs strictly outside any database transaction; the HTTP client logs the call itself,
            // with its status and duration (InventoryOrdersClientConfig)
            calledInventory = true
            inventoryProvisioningPort.provisionSessionInventory(session, seats)

            val completed =
                writeTx.execute {
                    // Ownership first: a worker whose claim was taken over must not touch the session either
                    if (!outboxPort.markCompleted(task)) return@execute false
                    val current =
                        sessionPort.findById(sessionId)
                            ?: error("Session '${sessionId.value}' not found when marking READY")
                    sessionPort.save(current.markReady())
                    true
                }
            if (completed == true) {
                logger.info("Provisioning completed for session '{}', state is now READY", sessionId.value)
            } else {
                logClaimLost(task)
            }
        } catch (ex: Exception) {
            if (calledInventory) {
                logger.warn(
                    "Provisioning attempt {} failed for session '{}' (outbox '{}'): {}",
                    attempt,
                    sessionId.value,
                    task.outboxId,
                    ex.message,
                )
            } else {
                // Failed before Inventory & Orders was called, e.g. while reading the configuration
                logger.warn(
                    "Provisioning attempt {} failed for session '{}' (outbox '{}') before calling Inventory & Orders: {}",
                    attempt,
                    sessionId.value,
                    task.outboxId,
                    ex.message,
                )
            }
            val attemptLimit = if (ex is ProvisioningRejectedException) 1 else maxAttempts
            handleFailedAttempt(task, ex.message ?: ex.javaClass.simpleName, attemptLimit)
        } finally {
            if (previousRequestId == null) MDC.remove(REQUEST_ID_MDC_KEY) else MDC.put(REQUEST_ID_MDC_KEY, previousRequestId)
        }
    }

    private fun loadConfiguration(task: ProvisioningOutboxTask): Pair<Session, List<PlanSeat>> {
        val session =
            sessionPort.findById(task.sessionId)
                ?: error("Session '${task.sessionId.value}' not found for outbox '${task.outboxId}'")
        return session to seatingPlanPort.findSeats(session.planId)
    }

    private fun handleFailedAttempt(
        task: ProvisioningOutboxTask,
        errorMessage: String,
        attemptLimit: Int,
    ) {
        val sessionId = task.sessionId
        writeTx.executeWithoutResult {
            when (outboxPort.recordFailure(task, errorMessage, attemptLimit)) {
                // Another worker owns the task now: its outcome, not this one, decides the task and the session
                null -> logClaimLost(task)
                OutboxStatus.FAILED -> {
                    logger.error("Provisioning of session '{}' failed permanently", sessionId.value)
                    val current = sessionPort.findById(sessionId) ?: return@executeWithoutResult
                    sessionPort.save(current.markProvisioningFailed())
                }
                else -> Unit
            }
        }
    }

    /**
     * The lease of [task] expired and another worker claimed it again (or the task is gone): the outcome of
     * this attempt is discarded. Provisioning is idempotent, so a duplicate call to Inventory is harmless.
     */
    private fun logClaimLost(task: ProvisioningOutboxTask) {
        logger.warn(
            "Claim {} of outbox '{}' for session '{}' is no longer held: the outcome of this attempt is discarded",
            task.claimGeneration,
            task.outboxId,
            task.sessionId.value,
        )
    }

    private companion object {
        const val REQUEST_ID_MDC_KEY = "requestId"
    }
}
