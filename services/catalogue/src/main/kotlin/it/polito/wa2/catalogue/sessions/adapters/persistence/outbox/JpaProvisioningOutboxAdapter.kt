package it.polito.wa2.catalogue.sessions.adapters.persistence.outbox

import it.polito.wa2.catalogue.common.application.ports.IdGenerator
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.sessions.application.ports.OutboxStatus
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxPort
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxTask
import it.polito.wa2.catalogue.sessions.domain.SessionId
import java.time.Clock
import java.time.Duration
import java.util.concurrent.ThreadLocalRandom
import org.springframework.stereotype.Repository

/**
 * JPA-backed implementation of [ProvisioningOutboxPort] backed by `session_provisioning_outbox`.
 * Joins the transaction of the calling use case: it never opens its own (L19).
 */
@Repository
class JpaProvisioningOutboxAdapter(
    private val outboxRepository: SpringDataOutboxRepository,
    private val idGenerator: IdGenerator,
    private val clock: Clock,
    properties: CatalogueProperties
) : ProvisioningOutboxPort {

    private val leaseDuration: Duration = properties.provisioningWorker.lease
    private val maxBackoff: Duration = properties.provisioningWorker.maxBackoff

    override fun enqueuePending(sessionId: SessionId, correlationId: String?) {
        val now = clock.instant()
        val existing = outboxRepository.findBySessionId(sessionId.value)
        if (existing == null) {
            outboxRepository.saveAndFlush(
                SessionProvisioningOutboxEntity(
                    outboxId = idGenerator.newId("out"),
                    sessionId = sessionId.value,
                    status = OutboxStatus.PENDING,
                    attemptCount = 0,
                    nextAttemptAt = now,
                    createdAt = now,
                    updatedAt = now,
                    correlationId = correlationId
                )
            )
        } else {
            // Re-enqueue a previously failed task for a fresh provisioning attempt,
            // traced from now on to the request that asked for it
            existing.status = OutboxStatus.PENDING
            existing.attemptCount = 0
            existing.lastError = null
            existing.nextAttemptAt = now
            existing.updatedAt = now
            existing.correlationId = correlationId
            outboxRepository.saveAndFlush(existing)
        }
    }

    override fun claimNextPending(): ProvisioningOutboxTask? {
        val record = outboxRepository.findNextPendingForUpdateSkipLocked() ?: return null
        val now = clock.instant()
        if (record.status == OutboxStatus.IN_PROGRESS) {
            // The previous worker's lease expired without an outcome: count that attempt as lost
            record.attemptCount += 1
            record.lastError = "Lease expired: previous provisioning attempt was interrupted"
        }
        record.status = OutboxStatus.IN_PROGRESS
        // While IN_PROGRESS, next_attempt_at is the lease expiry after which the task can be reclaimed
        record.nextAttemptAt = now.plus(leaseDuration)
        // A new fencing token: any worker still holding an earlier claim can no longer record an outcome
        record.claimGeneration += 1
        record.updatedAt = now
        val saved = outboxRepository.saveAndFlush(record)
        return ProvisioningOutboxTask(
            outboxId = saved.outboxId,
            sessionId = SessionId(saved.sessionId),
            attemptCount = saved.attemptCount,
            correlationId = saved.correlationId,
            claimGeneration = saved.claimGeneration
        )
    }

    override fun markCompleted(task: ProvisioningOutboxTask): Boolean {
        val record = lockIfStillClaimed(task) ?: return false
        record.status = OutboxStatus.COMPLETED
        record.lastError = null
        record.updatedAt = clock.instant()
        outboxRepository.saveAndFlush(record)
        return true
    }

    override fun recordFailure(task: ProvisioningOutboxTask, errorMessage: String, maxAttempts: Int): OutboxStatus? {
        val now = clock.instant()
        val record = lockIfStillClaimed(task) ?: return null
        val nextAttempt = record.attemptCount + 1
        record.attemptCount = nextAttempt
        record.lastError = errorMessage.take(1000)
        record.updatedAt = now

        val resultingStatus = if (nextAttempt >= maxAttempts) {
            OutboxStatus.FAILED
        } else {
            record.nextAttemptAt = now.plus(backoffWithFullJitter(nextAttempt))
            OutboxStatus.PENDING
        }

        record.status = resultingStatus
        outboxRepository.saveAndFlush(record)
        return resultingStatus
    }

    /**
     * Locks the row of [task] and returns it only if the claim of [task] is still the current one: the task
     * is `IN_PROGRESS` with the same generation. The check and the following update run under the row lock,
     * so a concurrent reclaim cannot slip in between (no check-then-act, L19).
     */
    private fun lockIfStillClaimed(task: ProvisioningOutboxTask): SessionProvisioningOutboxEntity? =
        outboxRepository.findByIdForUpdate(task.outboxId)?.takeIf {
            it.status == OutboxStatus.IN_PROGRESS && it.claimGeneration == task.claimGeneration
        }

    /**
     * Exponential backoff with full jitter (L13): the delay is drawn uniformly in [0, min(cap, 1s * 2^attempt)],
     * so replicas that failed together do not retry in synchronised waves.
     */
    private fun backoffWithFullJitter(attempt: Int): Duration {
        val exponentialMs = 1000L shl attempt.coerceAtMost(16)
        val boundMs = minOf(exponentialMs, maxBackoff.toMillis())
        return Duration.ofMillis(ThreadLocalRandom.current().nextLong(boundMs + 1))
    }
}
