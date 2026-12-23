package it.polito.wa2.catalogue.events.application

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * An event as seen by a caller, with whether it is public (`PUBLISHED`): only a public event may be stored
 * by shared caches. Both facts come from one read, so they never disagree.
 */
data class VisibleEvent(
    val event: Event,
    val isPublic: Boolean
)

/**
 * Application service handling read-only queries for events.
 */
@Service
class EventQueryService(
    private val eventPort: EventPort
) {
    /**
     * Returns the page of `PUBLISHED` events that follows [after] in event id order, with at most [limit]
     * items. `DRAFT` and `ARCHIVED` events are never listed, whoever the caller is.
     */
    @Transactional(readOnly = true)
    fun listPublishedEvents(after: EventId?, limit: Int): Page<Event, EventId> {
        val rows = eventPort.findPublishedAfter(after, limit + 1)
        return Page.fromLookahead(rows, limit) { it.eventId }
    }

    /**
     * Retrieves the event [eventId] as seen by [caller] (`null` for an anonymous request), with whether it
     * is public. A `PUBLISHED` event is visible to everyone; any other event only to its owner or an
     * administrator. A missing event and one the caller cannot see both throw [EventNotFoundException]
     * (HTTP 404), so the response does not reveal that a non-public event exists.
     */
    @Transactional(readOnly = true)
    fun getVisibleEvent(eventId: EventId, caller: Caller?): VisibleEvent {
        val event = eventPort.findById(eventId) ?: throw EventNotFoundException(eventId)
        val public = event.details.publicationState == EventPublicationState.PUBLISHED
        if (!public && caller?.canManage(event.organiserId) != true) {
            throw EventNotFoundException(eventId)
        }
        return VisibleEvent(event, public)
    }
}
