package it.polito.wa2.catalogue.sessions.application

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException

/**
 * Access check shared by every write on an existing session (replacement, publication): the owner or an
 * administrator may go on; anyone else gets [SessionNotFoundException] (HTTP 404) for a session that is not
 * public, as `GET /sessions/{id}` would answer, and `ForbiddenOperationException` (HTTP 403) for a public one
 * (L24). The publication state of the event is read only for such a caller.
 *
 * An application step rather than a domain rule: the rule itself is [Session.isPublic], this adds the
 * lookup of the event through [eventPort].
 */
internal fun ensureCanManageSession(
    caller: Caller,
    session: Session,
    eventPort: EventPort
) {
    caller.ensureCanManage(
        ownerId = session.organiserId,
        publiclyVisible = { session.isPublic(eventPort.findPublicationState(session.eventId)) },
        notFound = { SessionNotFoundException(session.sessionId) }
    ) { "session '${session.sessionId.value}'" }
}
