package it.polito.wa2.catalogue.events.application.ports

import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventPublicationState

/**
 * Outbound persistence port for [Event] aggregates.
 */
interface EventPort {
    /** Returns the publication state of [eventId], or `null` if the event does not exist. */
    fun findPublicationState(eventId: EventId): EventPublicationState?

    /** Finds an event by [eventId], or returns `null` if it does not exist. */
    fun findById(eventId: EventId): Event?

    /**
     * Returns at most [limit] `PUBLISHED` events ordered by event id, starting strictly after [after]
     * (from the first one when `null`).
     */
    fun findPublishedAfter(
        after: EventId?,
        limit: Int,
    ): List<Event>

    /** Inserts a new event and returns it as stored. */
    fun create(event: Event): Event

    /**
     * Saves an event whose [Event.version] must match the stored version.
     * Returns the stored event, with a new version if its details changed.
     * Throws `ConcurrentModificationException` if the versions differ.
     */
    fun save(event: Event): Event
}
