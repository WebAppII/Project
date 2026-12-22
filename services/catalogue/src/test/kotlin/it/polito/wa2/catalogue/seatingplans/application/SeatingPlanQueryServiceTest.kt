package it.polito.wa2.catalogue.seatingplans.application

import it.polito.wa2.catalogue.common.application.plan
import it.polito.wa2.catalogue.common.application.planId
import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.application.venueId
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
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
    fun `a page of plans keeps the order of the port and ends without a next key`() {
        val second = plan.copy(version = 2)
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(seatingPlanPort.findByVenue(venueId, null, 3)).thenReturn(listOf(plan, second))

        assertEquals(Page<SeatingPlan, Long>(listOf(plan, second), null), service.listSeatingPlans(venueId, afterVersion = null, limit = 2))
    }

    @Test
    fun `the extra plan fetched past the limit makes the version of the last plan the next key`() {
        val second = plan.copy(version = 2)
        val third = plan.copy(version = 3)
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(seatingPlanPort.findByVenue(venueId, 0, 3)).thenReturn(listOf(plan, second, third))

        assertEquals(Page(listOf(plan, second), 2L), service.listSeatingPlans(venueId, afterVersion = 0, limit = 2))
    }

    @Test
    fun `an existing venue without plans has a page without items`() {
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(seatingPlanPort.findByVenue(venueId, null, 51)).thenReturn(emptyList())

        assertTrue(service.listSeatingPlans(venueId, afterVersion = null, limit = 50).items.isEmpty())
    }

    @Test
    fun `the plans of a missing venue are reported as a missing venue`() {
        whenever(venuePort.findById(venueId)).thenReturn(null)

        assertFailsWith<VenueNotFoundException> { service.listSeatingPlans(venueId, afterVersion = null, limit = 50) }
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
