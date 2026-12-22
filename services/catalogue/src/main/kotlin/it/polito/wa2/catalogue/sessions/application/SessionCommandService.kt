package it.polito.wa2.catalogue.sessions.application

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.application.ForbiddenOperationException
import it.polito.wa2.catalogue.common.application.ports.IdGenerator
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.idempotency.application.IdempotentCommandRunner
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.application.ports.SessionPort
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotEditableException
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.Venue
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for draft session commands: creation and replacement of the sales configuration.
 */
@Service
class SessionCommandService(
    private val sessionPort: SessionPort,
    private val eventPort: EventPort,
    private val venuePort: VenuePort,
    private val seatingPlanPort: SeatingPlanPort,
    private val idGenerator: IdGenerator,
    private val idempotentCommands: IdempotentCommandRunner,
) {
    /**
     * Creates a `DRAFT` session for [eventId], idempotently under [rawIdempotencyKey].
     * The event owner can use their own venues. An administrator can use any venue.
     * The session belongs to the event organiser.
     * Throws [EventNotFoundException] if the event does not exist and
     * [DomainValidationException] if the venue, plan, schedule, or pricing is invalid.
     */
    @Transactional
    fun createSession(
        caller: Caller,
        eventId: EventId,
        rawIdempotencyKey: String?,
        configuration: SessionConfiguration,
    ): IdempotentResult<Session> {
        val scope = idempotentCommands.scope(caller.id, "POST:/events/${eventId.value}/sessions", rawIdempotencyKey)
        val requestHash = idempotentCommands.fingerprint(eventId.value, configuration)
        return idempotentCommands.run(scope, requestHash, Session::class) {
            val event = eventPort.findById(eventId) ?: throw EventNotFoundException(eventId)
            // A stranger learns nothing about an event that is not public (L24)
            caller.ensureCanManage(
                ownerId = event.organiserId,
                publiclyVisible = { event.details.publicationState == EventPublicationState.PUBLISHED },
                notFound = { EventNotFoundException(eventId) }
            ) { "event '${eventId.value}'" }
            val (venue, plan) = loadReferences(configuration)
            ensureVenueUsable(caller, event.organiserId, venue)
            sessionPort.create(
                Session.createDraft(
                    sessionId = SessionId(idGenerator.newId("ses")),
                    eventId = eventId,
                    organiserId = event.organiserId,
                    configuration = configuration,
                    venue = venue,
                    plan = plan,
                ),
            )
        }
    }

    /**
     * Replaces the configuration of the `DRAFT` session [sessionId] if [caller] owns it (or is an
     * administrator) and it is still at [expectedVersion] (from `If-Match`). Throws
     * `ForbiddenOperationException`, [ConcurrentModificationException] on a version mismatch and
     * `SessionNotEditableException` if the session is no longer a draft.
     * A stranger gets [SessionNotFoundException] for a session that is not public, as `GET /sessions/{id}`
     * would answer, and 403 only for a public one (L24); ownership is checked before the version.
     */
    @Transactional
    fun replaceSession(
        caller: Caller,
        sessionId: SessionId,
        expectedVersion: Long,
        configuration: SessionConfiguration,
    ): Session {
        val current = sessionPort.findById(sessionId) ?: throw SessionNotFoundException(sessionId)
        ensureCanManageSession(caller, current, eventPort)
        if (current.version != expectedVersion) {
            throw ConcurrentModificationException(
                "Session '${sessionId.value}' is at version ${current.version}, but If-Match expected $expectedVersion",
            )
        }
        // Report a non-editable session as such, before looking at the references in the body
        if (current.state != SessionStatus.DRAFT) {
            throw SessionNotEditableException(sessionId, current.state)
        }
        val (venue, plan) = loadReferences(configuration)
        ensureVenueUsable(caller, current.organiserId, venue)
        return sessionPort.save(current.reconfigure(configuration, venue, plan))
    }

    /** Loads the venue and seating plan referenced by the request body; unknown references are a 422. */
    private fun loadReferences(configuration: SessionConfiguration): Pair<Venue, SeatingPlan> {
        val venue =
            venuePort.findById(configuration.venueId)
                ?: throw DomainValidationException("Venue '${configuration.venueId.value}' does not exist")
        val plan =
            seatingPlanPort.findById(configuration.planId)
                ?: throw DomainValidationException("Seating plan '${configuration.planId.value}' does not exist")
        return venue to plan
    }

    /**
     * A session may only take place in a venue of the session's organiser; an administrator may
     * configure any venue. Otherwise throws [ForbiddenOperationException] (HTTP 403).
     */
    private fun ensureVenueUsable(
        caller: Caller,
        organiserId: OrganiserId,
        venue: Venue,
    ) {
        if (!caller.isAdmin && venue.organiserId != organiserId) {
            throw ForbiddenOperationException(
                "Organiser '${organiserId.value}' has no permission to use venue '${venue.venueId.value}'",
            )
        }
    }
}
