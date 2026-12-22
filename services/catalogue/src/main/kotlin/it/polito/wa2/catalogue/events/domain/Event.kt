package it.polito.wa2.catalogue.events.domain

import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.ResourceConflictException
import it.polito.wa2.catalogue.common.domain.ResourceNotFoundException
import it.polito.wa2.catalogue.common.domain.validate

/**
 * Publication lifecycle of an event. The allowed moves form a one-way state machine:
 *
 * ```
 * DRAFT ──> PUBLISHED ──> ARCHIVED
 *   └─────────────────────────┘
 * ```
 *
 * A published event cannot go back to `DRAFT`, because its sessions may already be on sale, and
 * `ARCHIVED` is terminal: archiving hides the event and leaves existing purchases unchanged.
 */
enum class EventPublicationState {
    DRAFT,
    PUBLISHED,
    ARCHIVED;

    /** Whether an event in this state may move to [target]; staying in the same state is always allowed. */
    fun canMoveTo(target: EventPublicationState): Boolean =
        target == this || target in ALLOWED_TARGETS.getValue(this)

    private companion object {
        val ALLOWED_TARGETS: Map<EventPublicationState, Set<EventPublicationState>> = mapOf(
            DRAFT to setOf(PUBLISHED, ARCHIVED),
            PUBLISHED to setOf(ARCHIVED),
            ARCHIVED to emptySet()
        )
    }
}

/** Editable details of an event, including its publication state. */
data class EventDetails(
    val title: String,
    val description: String,
    val publicationState: EventPublicationState
) {
    init {
        validate(title.isNotBlank()) { "Event title must not be blank" }
    }
}

/** A catalogue event owned by an organiser; its sessions can be published only while it is `PUBLISHED`. */
data class Event(
    val eventId: EventId,
    val organiserId: OrganiserId,
    val details: EventDetails,
    val version: Long
) {
    init {
        require(version >= 1) { "version must be >= 1" }
    }

    /**
     * Replaces the editable details; the version is advanced by persistence. An identical replacement is a
     * no-op. An archived event is read-only ([EventArchivedException]) and a move the publication state machine
     * does not allow throws [InvalidEventStateTransitionException]; both are HTTP 409.
     */
    fun replaceDetails(newDetails: EventDetails): Event {
        if (newDetails == details) return this
        val current = details.publicationState
        if (current == EventPublicationState.ARCHIVED) {
            throw EventArchivedException(eventId)
        }
        if (!current.canMoveTo(newDetails.publicationState)) {
            throw InvalidEventStateTransitionException(eventId, current, newDetails.publicationState)
        }
        return copy(details = newDetails)
    }

    companion object {
        /**
         * Creates a new event at version 1. Every event starts as `DRAFT`: the publication state is assigned
         * by the service, not by the request that creates it (L12), and changes only through [replaceDetails].
         */
        fun create(eventId: EventId, organiserId: OrganiserId, newEvent: NewEvent): Event =
            Event(
                eventId = eventId,
                organiserId = organiserId,
                details = EventDetails(newEvent.title, newEvent.description, EventPublicationState.DRAFT),
                version = 1,
            )
    }
}

/** What the organiser supplies to create an event: its details, without the publication state. */
data class NewEvent(
    val title: String,
    val description: String
) {
    init {
        validate(title.isNotBlank()) { "Event title must not be blank" }
    }
}

/** Thrown when an event does not exist (HTTP 404). */
class EventNotFoundException(eventId: EventId) : ResourceNotFoundException("Event", eventId.value)

/**
 * Thrown when a session is published while its parent event is not `PUBLISHED` (HTTP 409).
 */
class EventNotPublishedException(
    eventId: EventId,
    state: EventPublicationState
) : RuntimeException("Event '${eventId.value}' must be PUBLISHED before publishing its sessions (current: $state)")

/** Thrown when the publication state machine does not allow the requested move (HTTP 409). */
class InvalidEventStateTransitionException(
    eventId: EventId,
    current: EventPublicationState,
    target: EventPublicationState
) : ResourceConflictException("Cannot move event '${eventId.value}' from $current to $target")

/** Thrown when an archived event is modified: archiving is terminal (HTTP 409). */
class EventArchivedException(
    eventId: EventId
) : ResourceConflictException("Event '${eventId.value}' is ARCHIVED and can no longer be modified")
