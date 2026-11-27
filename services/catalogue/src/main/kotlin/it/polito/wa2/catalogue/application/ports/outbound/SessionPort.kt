package it.polito.wa2.catalogue.application.ports.outbound

import it.polito.wa2.catalogue.domain.sessions.Session
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.SessionPageKey
import it.polito.wa2.catalogue.domain.sessions.SessionStatus

/**
 * Outbound persistence port focused on querying and persisting [Session] aggregates.
 */
interface SessionPort {

    /** Finds a [Session] by its [SessionId], or returns `null` if not found. */
    fun findById(sessionId: SessionId): Session?

    /**
     * Returns at most [limit] sessions of [eventId] in [state], ordered by `(startsAt, sessionId)` and starting
     * strictly after [after] (from the first one when `null`), each with its price tiers and seat prices.
     */
    fun findByEventAndStateAfter(eventId: EventId, state: SessionStatus, after: SessionPageKey?, limit: Int): List<Session>

    /** Inserts a new [Session] with its price tiers and seat prices, and returns it as stored. */
    fun create(session: Session): Session

    /**
     * Persists an updated [Session] aggregate (state, schedule and pricing) and returns the saved domain state.
     * The aggregate's version must match the stored one, otherwise `ConcurrentModificationException` is thrown.
     */
    fun save(session: Session): Session
}
