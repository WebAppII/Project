package it.polito.wa2.catalogue.sessions.application

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.sessions.application.ports.SessionPort
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.sessions.domain.SessionPageKey
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * A session as seen by a caller, with whether it is public ([Session.isPublic]): only a public session may be
 * stored by shared caches. Both facts come from one read, so they never disagree.
 */
data class VisibleSession(
    val session: Session,
    val isPublic: Boolean
)

/**
 * Application service handling read-only queries for sessions.
 */
@Service
class SessionQueryService(
    private val sessionPort: SessionPort,
    private val eventPort: EventPort
) {
    /**
     * Retrieves the [Session] [sessionId] as seen by [caller] (`null` for an anonymous request), with whether
     * it is public. A public session is visible to everyone; any other session only to its owner or an
     * administrator. A missing session and one the caller cannot see both throw [SessionNotFoundException]
     * (HTTP 404), so the response does not reveal that a non-public session exists.
     */
    @Transactional(readOnly = true)
    fun getVisibleSession(sessionId: SessionId, caller: Caller?): VisibleSession {
        val session = sessionPort.findById(sessionId) ?: throw SessionNotFoundException(sessionId)
        val public = session.isPublic(eventPort.findPublicationState(session.eventId))
        if (!public && caller?.canManage(session.organiserId) != true) {
            throw SessionNotFoundException(sessionId)
        }
        return VisibleSession(session, public)
    }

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
