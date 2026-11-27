package it.polito.wa2.catalogue.application.venues

import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.idempotency.IdempotentCommandRunner
import it.polito.wa2.catalogue.application.idempotency.IdempotentResult
import it.polito.wa2.catalogue.application.ports.outbound.IdGenerator
import it.polito.wa2.catalogue.application.ports.outbound.VenuePort
import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import it.polito.wa2.catalogue.domain.venues.VenueNotFoundException
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for venue commands.
 */
@Service
class VenueCommandService(
    private val venuePort: VenuePort,
    private val idGenerator: IdGenerator,
    private val idempotentCommands: IdempotentCommandRunner
) {

    /**
     * Creates a venue owned by [caller], idempotently under [rawIdempotencyKey].
     * The organiser is derived from the caller, never from the request body.
     */
    @Transactional
    fun createVenue(caller: Caller, rawIdempotencyKey: String?, details: VenueDetails): IdempotentResult<Venue> {
        val scope = idempotentCommands.scope(caller.id, "POST:/venues", rawIdempotencyKey)
        return idempotentCommands.run(scope, idempotentCommands.fingerprint(details), Venue::class) {
            venuePort.create(
                Venue.create(
                    venueId = VenueId(idGenerator.newId("ven")),
                    organiserId = OrganiserId(caller.id),
                    details = details
                )
            )
        }
    }

    /**
     * Replaces the details of [venueId] if [caller] owns it (or is an administrator) and it is still at
     * [expectedVersion] (from `If-Match`); otherwise throws `ForbiddenOperationException` or
     * [ConcurrentModificationException]. Sessions keep their own time zone snapshot.
     */
    @Transactional
    fun replaceVenue(caller: Caller, venueId: VenueId, expectedVersion: Long, details: VenueDetails): Venue {
        val current = venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
        caller.ensureCanManage(current.organiserId) { "venue '${venueId.value}'" }
        if (current.version != expectedVersion) {
            throw ConcurrentModificationException(
                "Venue '${venueId.value}' is at version ${current.version}, but If-Match expected $expectedVersion"
            )
        }
        val updated = current.replaceDetails(details)
        // An unchanged representation keeps its version and ETag
        return if (updated == current) current else venuePort.save(updated)
    }
}
