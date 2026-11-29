package it.polito.wa2.catalogue.sessions.adapters.persistence.outbox

import org.springframework.data.jpa.repository.JpaRepository
import org.springframework.data.jpa.repository.Query

/**
 * Spring Data JPA repository for polling and updating session provisioning outbox tasks.
 */
interface SpringDataOutboxRepository : JpaRepository<SessionProvisioningOutboxEntity, String> {
    /** Finds the (unique) outbox task associated with a session. */
    fun findBySessionId(sessionId: String): SessionProvisioningOutboxEntity?

    /**
     * Selects and locks the next eligible task with `FOR UPDATE SKIP LOCKED` (L19).
     * A `PENDING` task is eligible when its retry time is due. An `IN_PROGRESS` task
     * is eligible when its lease, stored in `next_attempt_at`, has expired.
     */
    @Query(
        value = """
            SELECT *
            FROM session_provisioning_outbox
            WHERE status IN ('PENDING', 'IN_PROGRESS')
              AND next_attempt_at <= now()
            ORDER BY next_attempt_at ASC, created_at ASC
            LIMIT 1
            FOR UPDATE SKIP LOCKED
        """,
        nativeQuery = true,
    )
    fun findNextPendingForUpdateSkipLocked(): SessionProvisioningOutboxEntity?
}
