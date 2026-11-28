package it.polito.wa2.catalogue.adapters.outbound.persistence.seatingplans

import it.polito.wa2.catalogue.domain.common.ResourceConflictException
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.VenueId
import jakarta.persistence.EntityManager
import jakarta.persistence.PersistenceException
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import org.mockito.kotlin.any
import org.mockito.kotlin.mock
import org.mockito.kotlin.never
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever

class JpaSeatingPlanAdapterTest {
    private val plans = mock<SpringDataSeatingPlanRepository>()
    private val seats = mock<SpringDataPlanSeatRepository>()
    private val entityManager = mock<EntityManager>()
    private val adapter = JpaSeatingPlanAdapter(plans, seats, entityManager)

    @Test
    fun `find operations handle missing records, pages, seats, and versions`() {
        whenever(plans.findById("missing")).thenReturn(Optional.empty())
        assertNull(adapter.findById(PlanId("missing")))
        whenever(plans.findByVenueIdOrderByVersionAscPlanIdAsc("empty")).thenReturn(emptyList())
        assertEquals(emptyList(), adapter.findByVenue(VenueId("empty")))
        verify(seats, never()).findByPlanIdInOrderByPlanIdAscSeatIdAsc(any())

        val planEntity = SeatingPlanEntity("plan", "venue", 1, "Main")
        val seatEntity = PlanSeatEntity("plan", "seat", "Main", "A", "1")
        whenever(plans.findById("plan")).thenReturn(Optional.of(planEntity))
        whenever(seats.findByPlanIdOrderBySeatIdAsc("plan")).thenReturn(listOf(seatEntity))
        assertEquals(listOf(PlanSeat("seat", "Main", "A", "1")), adapter.findSeats(PlanId("plan")))
        assertEquals(
            SeatingPlan(PlanId("plan"), VenueId("venue"), 1, "Main", listOf(PlanSeat("seat", "Main", "A", "1"))),
            adapter.findById(PlanId("plan"))
        )
        whenever(plans.findByVenueIdOrderByVersionAscPlanIdAsc("venue")).thenReturn(listOf(planEntity))
        whenever(seats.findByPlanIdInOrderByPlanIdAscSeatIdAsc(listOf("plan"))).thenReturn(listOf(seatEntity))
        assertEquals(
            listOf(adapter.findById(PlanId("plan"))),
            adapter.findByVenue(VenueId("venue"))
        )
        whenever(plans.findMaxVersion("venue")).thenReturn(2L)
        assertEquals(3L, adapter.nextVersion(VenueId("venue")))
    }

    @Test
    fun `create maps uniqueness races and missing post-insert rows`() {
        val plan = SeatingPlan.create(
            PlanId("plan"),
            VenueId("venue"),
            1,
            "Main",
            listOf(PlanSeat("seat", "Main", "A", "1"))
        )
        org.mockito.kotlin.doThrow(PersistenceException("unique constraint"))
            .whenever(entityManager).flush()
        assertFailsWith<ResourceConflictException> { adapter.create(plan) }

        org.mockito.kotlin.doNothing().whenever(entityManager).flush()
        whenever(plans.findById("plan")).thenReturn(Optional.empty())
        assertFailsWith<IllegalStateException> { adapter.create(plan) }
    }
}
