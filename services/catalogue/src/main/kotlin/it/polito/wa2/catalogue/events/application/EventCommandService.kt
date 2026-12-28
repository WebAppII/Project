package it.polito.wa2.catalogue.events.application

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.application.ports.IdGenerator
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.events.domain.NewEvent
import it.polito.wa2.catalogue.idempotency.application.IdempotentCommandRunner
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for event commands: creation and replacement of details and publication state.
 */
@Service
class EventCommandService(
    private val eventPort: EventPort,
    private val idGenerator: IdGenerator,
    private val idempotentCommands: IdempotentCommandRunner
) {

    /**
     * Creates a `DRAFT` event owned by [caller], idempotently under [rawIdempotencyKey].
     */
    @Transactional
    fun createEvent(caller: Caller, rawIdempotencyKey: String?, newEvent: NewEvent): IdempotentResult<Event> {
        val scope = idempotentCommands.scope(caller.id, "POST:/events", rawIdempotencyKey)
        return idempotentCommands.run(scope, idempotentCommands.fingerprint(newEvent), Event::class) {
            eventPort.create(
                Event.create(
                    eventId = EventId(idGenerator.newId("evt")),
                    organiserId = OrganiserId(caller.id),
                    newEvent = newEvent
                )
            )
        }
    }

    /**
     * Replaces the details and publication state of [eventId] if [caller] owns it (or is an administrator)
     * and it is still at [expectedVersion] (from `If-Match`); otherwise throws `ForbiddenOperationException`
     * or [ConcurrentModificationException]. Illegal publication transitions are rejected by the domain.
     * A stranger gets [EventNotFoundException] for an event that is not `PUBLISHED`, as `GET /events/{id}`
     * would answer, and 403 only for a published one, whose existence is public anyway (L24).
     * Ownership is checked before the version, so a 412 never reveals a private event either.
     */
    @Transactional
    fun replaceEvent(caller: Caller, eventId: EventId, expectedVersion: Long, details: EventDetails): Event {
        val current = eventPort.findById(eventId) ?: throw EventNotFoundException(eventId)
        caller.ensureCanManage(
            ownerId = current.organiserId,
            publiclyVisible = { current.details.publicationState == EventPublicationState.PUBLISHED },
            notFound = { EventNotFoundException(eventId) }
        ) { "event '${eventId.value}'" }
        if (current.version != expectedVersion) {
            throw ConcurrentModificationException(
                "Event '${eventId.value}' is at version ${current.version}, but If-Match expected $expectedVersion"
            )
        }
        val updated = current.replaceDetails(details)
        // An unchanged representation keeps its version and ETag
        return if (updated == current) current else eventPort.save(updated)
    }
}
