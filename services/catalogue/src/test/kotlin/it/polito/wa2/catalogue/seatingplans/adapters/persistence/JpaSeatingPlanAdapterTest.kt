package it.polito.wa2.catalogue.seatingplans.adapters.persistence

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import jakarta.persistence.EntityManager
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertFailsWith

/**
 * Tests how the adapter reports a missing plan when it tries to reload it after insertion.
 * The integration tests cover reads and concurrent version allocation on PostgreSQL (L22).
 */
class JpaSeatingPlanAdapterTest {
    @Test
    fun `create reports when the inserted plan cannot be reloaded`() {
        // Arrange
        val plans = mock<SpringDataSeatingPlanRepository>()
        whenever(plans.findById("plan")).thenReturn(Optional.empty())
        val adapter = JpaSeatingPlanAdapter(plans, mock<SpringDataPlanSeatRepository>(), mock<EntityManager>())
        val plan = SeatingPlan.create(PlanId("plan"), VenueId("venue"), 1, "Main", listOf(PlanSeat(SeatId("seat"), "Main", "A", "1")))

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { adapter.create(plan) }

        // Assert
        assertFailsWith<IllegalStateException>(block = actionUnderTest)
    }
}
