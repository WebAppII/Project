package it.polito.wa2.catalogue.seatingplans.application

import it.polito.wa2.catalogue.common.application.plan
import it.polito.wa2.catalogue.common.application.planId
import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.application.venueId
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlanNotFoundException
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever

/** Queries on seating plans (L21 Part 02): the ports are stubbed, the real service logic runs. */
class SeatingPlanQueryServiceTest {
    private val venuePort: VenuePort = mock()
    private val seatingPlanPort: SeatingPlanPort = mock()
    private val service = SeatingPlanQueryService(venuePort, seatingPlanPort)

    @Test
    fun `the plans of an existing venue are listed in the order of the port`() {
        val second = plan.copy(version = 2)
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(seatingPlanPort.findByVenue(venueId)).thenReturn(listOf(plan, second))

        assertEquals(listOf(plan, second), service.listSeatingPlans(venueId))
    }

    @Test
    fun `an existing venue without plans has an empty list`() {
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(seatingPlanPort.findByVenue(venueId)).thenReturn(emptyList())

        assertTrue(service.listSeatingPlans(venueId).isEmpty())
    }

    @Test
    fun `the plans of a missing venue are reported as a missing venue`() {
        whenever(venuePort.findById(venueId)).thenReturn(null)

        assertFailsWith<VenueNotFoundException> { service.listSeatingPlans(venueId) }
    }

    @Test
    fun `an existing plan is returned`() {
        whenever(seatingPlanPort.findById(planId)).thenReturn(plan)

        assertEquals(plan, service.getSeatingPlan(planId))
    }

    @Test
    fun `a missing plan is reported as not found`() {
        whenever(seatingPlanPort.findById(planId)).thenReturn(null)

        assertFailsWith<SeatingPlanNotFoundException> { service.getSeatingPlan(planId) }
    }
}
