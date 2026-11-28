package it.polito.wa2.catalogue.application.sessions

import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.ports.outbound.EventPort
import it.polito.wa2.catalogue.application.ports.outbound.SessionPort
import it.polito.wa2.catalogue.domain.common.Page
import it.polito.wa2.catalogue.domain.events.EventNotFoundException
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.Session
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.SessionNotFoundException
import it.polito.wa2.catalogue.domain.sessions.SessionPageKey
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service handling read-only queries for sessions.
 */
@Service
class SessionQueryService(
    private val sessionPort: SessionPort,
    private val eventPort: EventPort
) {
    /**
     * Retrieves the [Session] [sessionId] as seen by [caller] (`null` for an anonymous request).
     * A public session is visible to everyone; any other session only to its owner or an administrator.
     * A missing session and one the caller cannot see both throw [SessionNotFoundException] (HTTP 404),
     * so the response does not reveal that a non-public session exists.
     */
    @Transactional(readOnly = true)
    fun getVisibleSession(sessionId: SessionId, caller: Caller?): Session {
        val session = sessionPort.findById(sessionId) ?: throw SessionNotFoundException(sessionId)
        if (!isPublic(session) && caller?.canManage(session.organiserId) != true) {
            throw SessionNotFoundException(sessionId)
        }
        return session
    }

    /**
     * Whether [session] is public: `READY` and belonging to a `PUBLISHED` event. Only a public session
     * may be stored by shared caches.
     */
    @Transactional(readOnly = true)
    fun isPublic(session: Session): Boolean =
        session.state == SessionStatus.READY &&
            eventPort.findPublicationState(session.eventId) == EventPublicationState.PUBLISHED

    /**
     * Returns the page of `READY` sessions of [eventId] that follows [after], with at most [limit] items.
     * Only sessions of a `PUBLISHED` event are public: for any other event, or a missing one, it throws
     * [EventNotFoundException], so a draft event cannot be discovered through its sessions.
     */
    @Transactional(readOnly = true)
    fun listPublicSessions(eventId: EventId, after: SessionPageKey?, limit: Int): Page<Session, SessionPageKey> {
        if (eventPort.findPublicationState(eventId) != EventPublicationState.PUBLISHED) {
            throw EventNotFoundException(eventId)
        }
        val rows = sessionPort.findByEventAndStateAfter(eventId, SessionStatus.READY, after, limit + 1)
        return Page.fromLookahead(rows, limit) { SessionPageKey(it.startsAt, it.sessionId) }
    }
}
