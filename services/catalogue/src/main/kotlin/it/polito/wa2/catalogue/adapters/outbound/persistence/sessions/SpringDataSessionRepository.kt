package it.polito.wa2.catalogue.adapters.outbound.persistence.sessions

import it.polito.wa2.catalogue.domain.sessions.SessionStatus
import org.springframework.data.domain.Limit
import org.springframework.data.jpa.repository.JpaRepository
import org.springframework.data.jpa.repository.Query
import org.springframework.data.repository.query.Param
import java.time.Instant

/**
 * Spring Data JPA repository for [SessionEntity].
 */
interface SpringDataSessionRepository : JpaRepository<SessionEntity, String> {

    /** Fetches a session along with its `priceTiers` collection. */
    @Query(
        """
        select distinct s
        from SessionEntity s
        left join fetch s.priceTiers
        where s.sessionId = :sessionId
        """
    )
    fun findWithPriceTiersById(@Param("sessionId") sessionId: String): SessionEntity?

    /** Fetches a session along with its `seatPrices` collection. */
    @Query(
        """
        select distinct s
        from SessionEntity s
        left join fetch s.seatPrices
        where s.sessionId = :sessionId
        """
    )
    fun findWithSeatPricesById(@Param("sessionId") sessionId: String): SessionEntity?

    /** First page of the sessions of [eventId] in [state], ordered by `(startsAt, sessionId)`. */
    @Query(
        """
        select s from SessionEntity s
        where s.eventId = :eventId and s.state = :state
        order by s.startsAt, s.sessionId
        """
    )
    fun findFirstPageByEvent(
        @Param("eventId") eventId: String,
        @Param("state") state: SessionStatus,
        limit: Limit
    ): List<SessionEntity>

    /**
     * Keyset page of the sessions of [eventId] in [state] after `(afterStartsAt, afterSessionId)`.
     * The predicate is the expanded form of the row comparison `(starts_at, session_id) > (:a, :b)`,
     * which the index `idx_sessions_event_starts_id` serves with a single seek (L18).
     */
    @Query(
        """
        select s from SessionEntity s
        where s.eventId = :eventId and s.state = :state
          and (s.startsAt > :afterStartsAt
               or (s.startsAt = :afterStartsAt and s.sessionId > :afterSessionId))
        order by s.startsAt, s.sessionId
        """
    )
    fun findPageByEventAfter(
        @Param("eventId") eventId: String,
        @Param("state") state: SessionStatus,
        @Param("afterStartsAt") afterStartsAt: Instant,
        @Param("afterSessionId") afterSessionId: String,
        limit: Limit
    ): List<SessionEntity>

    /** Loads the `priceTiers` of the sessions [sessionIds] with one query, instead of one per session (N+1). */
    @Query(
        """
        select distinct s
        from SessionEntity s
        left join fetch s.priceTiers
        where s.sessionId in :sessionIds
        """
    )
    fun fetchPriceTiers(@Param("sessionIds") sessionIds: Collection<String>): List<SessionEntity>

    /** Loads the `seatPrices` of the sessions [sessionIds] with one query, instead of one per session (N+1). */
    @Query(
        """
        select distinct s
        from SessionEntity s
        left join fetch s.seatPrices
        where s.sessionId in :sessionIds
        """
    )
    fun fetchSeatPrices(@Param("sessionIds") sessionIds: Collection<String>): List<SessionEntity>
}
