package it.polito.wa2.catalogue.application.seatingplans

import it.polito.wa2.catalogue.application.ports.outbound.SeatingPlanPort
import it.polito.wa2.catalogue.application.ports.outbound.VenuePort
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlanNotFoundException
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.VenueNotFoundException
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for the read side of seating plans. Plans and their numbered seats are public;
 * seat availability belongs to Inventory & Orders.
 */
@Service
class SeatingPlanQueryService(
    private val venuePort: VenuePort,
    private val seatingPlanPort: SeatingPlanPort
) {

    /**
     * Returns the plans of [venueId] ordered by version and then plan id, or an empty list if the venue
     * has none. Throws [VenueNotFoundException] if the venue does not exist, so a missing venue is not
     * confused with a venue without plans.
     */
    @Transactional(readOnly = true)
    fun listSeatingPlans(venueId: VenueId): List<SeatingPlan> {
        venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
        return seatingPlanPort.findByVenue(venueId)
    }

    /** Returns [planId] with its seats or throws [SeatingPlanNotFoundException] if it does not exist. */
    @Transactional(readOnly = true)
    fun getSeatingPlan(planId: PlanId): SeatingPlan =
        seatingPlanPort.findById(planId) ?: throw SeatingPlanNotFoundException(planId)
}
