package it.polito.wa2.catalogue.application.events

import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.idempotency.IdempotentCommandRunner
import it.polito.wa2.catalogue.application.idempotency.IdempotentResult
import it.polito.wa2.catalogue.application.ports.outbound.EventPort
import it.polito.wa2.catalogue.application.ports.outbound.IdGenerator
import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventNotFoundException
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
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
     * Creates an event owned by [caller], idempotently under [rawIdempotencyKey].
     */
    @Transactional
    fun createEvent(caller: Caller, rawIdempotencyKey: String?, details: EventDetails): IdempotentResult<Event> {
        val scope = idempotentCommands.scope(caller.id, "POST:/events", rawIdempotencyKey)
        return idempotentCommands.run(scope, idempotentCommands.fingerprint(details), Event::class) {
            eventPort.create(
                Event.create(
                    eventId = EventId(idGenerator.newId("evt")),
                    organiserId = OrganiserId(caller.id),
                    details = details
                )
            )
        }
    }

    /**
     * Replaces the details and publication state of [eventId] if [caller] owns it (or is an administrator)
     * and it is still at [expectedVersion] (from `If-Match`); otherwise throws `ForbiddenOperationException`
     * or [ConcurrentModificationException]. Illegal publication transitions are rejected by the domain.
     */
    @Transactional
    fun replaceEvent(caller: Caller, eventId: EventId, expectedVersion: Long, details: EventDetails): Event {
        val current = eventPort.findById(eventId) ?: throw EventNotFoundException(eventId)
        caller.ensureCanManage(current.organiserId) { "event '${eventId.value}'" }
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
