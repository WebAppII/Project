package it.polito.wa2.catalogue.application.events

import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.ports.outbound.EventPort
import it.polito.wa2.catalogue.domain.common.Page
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventNotFoundException
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.EventId
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for the read side of events: the public catalogue and the event details.
 */
@Service
class EventQueryService(
    private val eventPort: EventPort
) {

    /** Returns the page of `PUBLISHED` events that follows [after], with at most [limit] items. */
    @Transactional(readOnly = true)
    fun listPublishedEvents(after: EventId?, limit: Int): Page<Event, EventId> =
        Page.fromLookahead(eventPort.findPublishedAfter(after, limit + 1), limit) { it.eventId }

    /**
     * Returns [eventId] if [caller] may see it: a `PUBLISHED` event is public, any other state is visible
     * only to its organiser or an administrator. A hidden event is reported as missing, so its existence
     * is not disclosed.
     */
    @Transactional(readOnly = true)
    fun getVisibleEvent(eventId: EventId, caller: Caller?): Event {
        val event = eventPort.findById(eventId) ?: throw EventNotFoundException(eventId)
        val visible = event.details.publicationState == EventPublicationState.PUBLISHED ||
            caller?.canManage(event.organiserId) == true
        if (!visible) throw EventNotFoundException(eventId)
        return event
    }
}
