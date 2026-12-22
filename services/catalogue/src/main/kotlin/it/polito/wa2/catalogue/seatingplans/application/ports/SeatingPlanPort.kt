package it.polito.wa2.catalogue.seatingplans.application.ports

import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan

/**
 * Outbound persistence port for immutable seating plans and their seats.
 */
interface SeatingPlanPort {

    /** Returns all seats of [planId], ordered by seat identifier. */
    fun findSeats(planId: PlanId): List<PlanSeat>

    /** Finds a seating plan with its seats, or returns `null` if it does not exist. */
    fun findById(planId: PlanId): SeatingPlan?

    /**
     * Returns at most [limit] seating plans of [venueId] with their seats, ordered by version, starting strictly
     * after [afterVersion] (from the first one when `null`). Seats are loaded with one query for all the plans
     * returned, not one per plan (no N+1, L18).
     */
    fun findByVenue(
        venueId: VenueId,
        afterVersion: Long?,
        limit: Int,
    ): List<SeatingPlan>

    /** Returns the version the next plan of [venueId] must take (1 for the first plan). */
    fun nextVersion(venueId: VenueId): Long

    /**
     * Inserts a new plan with its seats and returns it as stored.
     * Throws `ResourceConflictException` if a concurrent request took the same version.
     */
    fun create(plan: SeatingPlan): SeatingPlan
}
