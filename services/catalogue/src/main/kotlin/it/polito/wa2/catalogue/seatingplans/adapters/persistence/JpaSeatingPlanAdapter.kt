package it.polito.wa2.catalogue.seatingplans.adapters.persistence

import it.polito.wa2.catalogue.common.adapters.persistence.isUniqueViolationOf
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.ResourceConflictException
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import jakarta.persistence.EntityManager
import jakarta.persistence.PersistenceException
import org.springframework.data.domain.Limit
import org.springframework.stereotype.Repository

/**
 * JPA-backed implementation of [SeatingPlanPort] backed by `seating_plans` and `plan_seats`.
 * Joins the transaction of the calling use case: it never opens its own (L19).
 */
@Repository
class JpaSeatingPlanAdapter(
    private val seatingPlanRepository: SpringDataSeatingPlanRepository,
    private val planSeatRepository: SpringDataPlanSeatRepository,
    private val entityManager: EntityManager,
) : SeatingPlanPort {
    override fun findSeats(planId: PlanId): List<PlanSeat> =
        planSeatRepository.findByPlanIdOrderBySeatIdAsc(planId.value).map { it.toDomain() }

    override fun findById(planId: PlanId): SeatingPlan? {
        val plan = seatingPlanRepository.findById(planId.value).orElse(null) ?: return null
        return plan.toDomain(findSeats(planId))
    }

    override fun findByVenue(venueId: VenueId, afterVersion: Long?, limit: Int): List<SeatingPlan> {
        val plans =
            if (afterVersion == null) {
                seatingPlanRepository.findByVenueIdOrderByVersionAsc(venueId.value, Limit.of(limit))
            } else {
                seatingPlanRepository.findByVenueIdAndVersionGreaterThanOrderByVersionAsc(
                    venueId.value,
                    afterVersion,
                    Limit.of(limit),
                )
            }
        if (plans.isEmpty()) return emptyList()
        val seatsByPlan =
            planSeatRepository
                .findByPlanIdInOrderByPlanIdAscSeatIdAsc(plans.map { it.planId })
                .groupBy({ it.planId }, { it.toDomain() })
        return plans.map { it.toDomain(seatsByPlan[it.planId].orEmpty()) }
    }

    private fun SeatingPlanEntity.toDomain(seats: List<PlanSeat>) =
        SeatingPlan(
            planId = PlanId(planId),
            venueId = VenueId(venueId),
            version = version,
            name = name,
            seats = seats,
        )

    override fun nextVersion(venueId: VenueId): Long = seatingPlanRepository.findMaxVersion(venueId.value) + 1

    override fun create(plan: SeatingPlan): SeatingPlan {
        try {
            entityManager.persist(
                SeatingPlanEntity(
                    planId = plan.planId.value,
                    venueId = plan.venueId.value,
                    version = plan.version,
                    name = plan.name,
                ),
            )
            plan.seats.forEach { seat ->
                entityManager.persist(
                    PlanSeatEntity(
                        planId = plan.planId.value,
                        seatId = seat.seatId.value,
                        sector = seat.sector,
                        row = seat.row,
                        number = seat.number,
                    ),
                )
            }
            entityManager.flush()
        } catch (ex: PersistenceException) {
            // Concurrent creations for the same venue can collide on the (venue_id, version) unique constraint (L19);
            // any other failure (a timeout, a lost connection) is not a conflict and stays a server error.
            if (!ex.isUniqueViolationOf(VENUE_VERSION_CONSTRAINT)) throw ex
            throw ResourceConflictException(
                "Another seating plan was created concurrently for venue '${plan.venueId.value}'; retry the request",
            )
        }
        return findById(plan.planId) ?: error("Seating plan '${plan.planId.value}' not found after insert")
    }

    private companion object {
        /** Unique constraint on `seating_plans (venue_id, version)`, declared in `V1__init.sql`. */
        const val VENUE_VERSION_CONSTRAINT = "uq_seating_plans_venue_version"
    }
}
