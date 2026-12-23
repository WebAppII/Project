package it.polito.wa2.catalogue.sessions.application.ports

import it.polito.wa2.catalogue.sessions.domain.SessionId

/** Processing lifecycle status of a transactional outbox entry. */
enum class OutboxStatus {
    PENDING,
    IN_PROGRESS,
    COMPLETED,
    FAILED,
}

/**
 * Claimed outbox work item handed off to the background provisioning worker.
 */
data class ProvisioningOutboxTask(
    val outboxId: String,
    val sessionId: SessionId,
    val correlationId: String,
    val attemptCount: Int,
)

/**
 * Outbound persistence port for enqueuing, claiming, and updating session provisioning outbox tasks.
 */
interface ProvisioningOutboxPort {
    /** Enqueues or resets a `PENDING` provisioning outbox task for [sessionId] and its originating request. */
    fun enqueuePending(sessionId: SessionId, correlationId: String)

    /**
     * Claims the next eligible task and marks it as `IN_PROGRESS` under a time-limited lease.
     * A task is eligible when its retry time is due or its previous lease has expired.
     * Returns `null` if no task can be claimed.
     */
    fun claimNextPending(): ProvisioningOutboxTask?

    /** Marks the outbox task [outboxId] as `COMPLETED`. */
    fun markCompleted(outboxId: String)

    /**
     * Records a failed provisioning attempt for [outboxId], scheduling a retry with backoff
     * or marking the task `FAILED` once [maxAttempts] is reached.
     */
    fun recordFailure(
        outboxId: String,
        errorMessage: String,
        maxAttempts: Int,
    ): OutboxStatus
}
