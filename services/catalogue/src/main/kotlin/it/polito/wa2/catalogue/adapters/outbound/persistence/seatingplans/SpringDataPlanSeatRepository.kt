package it.polito.wa2.catalogue.adapters.outbound.persistence.seatingplans

import org.springframework.data.jpa.repository.JpaRepository

/** Spring Data JPA repository for [PlanSeatEntity]. */
interface SpringDataPlanSeatRepository : JpaRepository<PlanSeatEntity, PlanSeatId> {

    fun findByPlanIdOrderBySeatIdAsc(planId: String): List<PlanSeatEntity>

    /** Seats of all [planIds] in one statement, so listing N plans costs two queries instead of N+1. */
    fun findByPlanIdInOrderByPlanIdAscSeatIdAsc(planIds: Collection<String>): List<PlanSeatEntity>
}
