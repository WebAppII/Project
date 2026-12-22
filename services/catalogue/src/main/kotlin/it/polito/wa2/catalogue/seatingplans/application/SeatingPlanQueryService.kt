package it.polito.wa2.catalogue.seatingplans.application

import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlanNotFoundException
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service handling read-only queries for seating plans. Seating plans are public catalogue
 * data, so the results never depend on the caller.
 */
@Service
class SeatingPlanQueryService(
    private val venuePort: VenuePort,
    private val seatingPlanPort: SeatingPlanPort
) {
    /**
     * Returns the page of seating plans of [venueId] that follows the plan at version [afterVersion], with their
     * seats, ordered by version, with at most [limit] items (an empty page if the venue has none). Throws
     * [VenueNotFoundException] (HTTP 404) if the venue does not exist, so a missing venue is not mistaken for one
     * without plans.
     */
    @Transactional(readOnly = true)
    fun listSeatingPlans(venueId: VenueId, afterVersion: Long?, limit: Int): Page<SeatingPlan, Long> {
        venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
        val rows = seatingPlanPort.findByVenue(venueId, afterVersion, limit + 1)
        return Page.fromLookahead(rows, limit) { it.version }
    }

    /**
     * Returns the seating plan [planId] with its seats in seat id order, or throws
     * [SeatingPlanNotFoundException] (HTTP 404) if it does not exist.
     */
    @Transactional(readOnly = true)
    fun getSeatingPlan(planId: PlanId): SeatingPlan =
        seatingPlanPort.findById(planId) ?: throw SeatingPlanNotFoundException(planId)
}
