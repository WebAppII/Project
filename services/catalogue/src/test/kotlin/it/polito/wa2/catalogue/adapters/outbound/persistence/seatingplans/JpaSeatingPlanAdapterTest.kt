package it.polito.wa2.catalogue.adapters.outbound.persistence.seatingplans

import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.VenueId
import jakarta.persistence.EntityManager
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertFailsWith
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever

/**
 * The behaviour of the adapter on PostgreSQL (reads, version race on the unique index) is tested in the
 * `integration` package. This class keeps only what a real database cannot be made to do: a plan that
 * vanishes right after its own insert.
 */
class JpaSeatingPlanAdapterTest {

    @Test
    fun `create reports when the inserted plan cannot be reloaded`() {
        val plans = mock<SpringDataSeatingPlanRepository>()
        whenever(plans.findById("plan")).thenReturn(Optional.empty())
        val adapter = JpaSeatingPlanAdapter(plans, mock<SpringDataPlanSeatRepository>(), mock<EntityManager>())
        val plan = SeatingPlan.create(PlanId("plan"), VenueId("venue"), 1, "Main", listOf(PlanSeat("seat", "Main", "A", "1")))

        assertFailsWith<IllegalStateException> { adapter.create(plan) }
    }
}
