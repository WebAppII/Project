package it.polito.wa2.catalogue.seatingplans.application

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.application.ports.IdGenerator
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.idempotency.application.IdempotentCommandRunner
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for seating plan commands.
 */
@Service
class SeatingPlanCommandService(
    private val venuePort: VenuePort,
    private val seatingPlanPort: SeatingPlanPort,
    private val idGenerator: IdGenerator,
    private val idempotentCommands: IdempotentCommandRunner
) {

    /**
     * Creates an immutable seating plan for [venueId] with the next version of that venue,
     * idempotently under [rawIdempotencyKey]. Only the venue owner or an administrator may do it.
     * Throws [VenueNotFoundException] if the venue does not exist.
     */
    @Transactional
    fun createSeatingPlan(
        caller: Caller,
        venueId: VenueId,
        rawIdempotencyKey: String?,
        name: String,
        seats: List<PlanSeat>
    ): IdempotentResult<SeatingPlan> {
        val scope = idempotentCommands.scope(caller.id, "POST:/venues/${venueId.value}/seating-plans", rawIdempotencyKey)
        val requestHash = idempotentCommands.fingerprint(venueId.value, name, seats)
        return idempotentCommands.run(scope, requestHash, SeatingPlan::class) {
            val venue = venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
            caller.ensureCanManage(venue.organiserId) { "venue '${venueId.value}'" }
            seatingPlanPort.create(
                SeatingPlan.create(
                    planId = PlanId(idGenerator.newId("plan")),
                    venueId = venueId,
                    version = seatingPlanPort.nextVersion(venueId),
                    name = name,
                    seats = seats
                )
            )
        }
    }
}
