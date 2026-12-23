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
 *
 * [correlationId] is the id of the request that enqueued the task, or `null` when it is unknown
 * (rows written before it was recorded). [claimGeneration] identifies this claim: a later claim of the
 * same task, after the lease expired, gets a higher one, and the outcome of this claim is then discarded.
 */
data class ProvisioningOutboxTask(
    val outboxId: String,
    val sessionId: SessionId,
    val attemptCount: Int,
    val correlationId: String?,
    val claimGeneration: Long,
)

/**
 * Outbound persistence port for enqueuing, claiming, and updating session provisioning outbox tasks.
 */
interface ProvisioningOutboxPort {
    /**
     * Enqueues or resets a `PENDING` provisioning outbox task for [sessionId], recording the
     * [correlationId] of the enqueuing request so that background attempts can be traced back to it (L25).
     */
    fun enqueuePending(sessionId: SessionId, correlationId: String?)

    /**
     * Claims the next eligible task and marks it as `IN_PROGRESS` under a time-limited lease.
     * A task is eligible when its retry time is due or its previous lease has expired.
     * Returns `null` if no task can be claimed.
     */
    fun claimNextPending(): ProvisioningOutboxTask?

    /**
     * Marks the claimed [task] as `COMPLETED`, provided the claim is still held: the task is `IN_PROGRESS`
     * with the generation of [task]. Returns `false`, changing nothing, when another worker took the task
     * over after the lease expired, or the task no longer exists.
     */
    fun markCompleted(task: ProvisioningOutboxTask): Boolean

    /**
     * Records a failed provisioning attempt of the claimed [task], scheduling a retry with backoff
     * or marking the task `FAILED` once [maxAttempts] is reached, and returns the resulting status.
     * Returns `null`, changing nothing, when the claim is no longer held (see [markCompleted]).
     */
    fun recordFailure(
        task: ProvisioningOutboxTask,
        errorMessage: String,
        maxAttempts: Int,
    ): OutboxStatus?
}
