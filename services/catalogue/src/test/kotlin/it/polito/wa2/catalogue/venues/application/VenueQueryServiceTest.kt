package it.polito.wa2.catalogue.venues.application

import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.application.venueId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever

/** Queries on venues (L21 Part 02): the port is stubbed, the real service logic runs. */
class VenueQueryServiceTest {
    private val venuePort: VenuePort = mock()
    private val service = VenueQueryService(venuePort)

    @Test
    fun `the venues are listed in the order of the port`() {
        val other = venue.copy(venueId = VenueId("venue-2"))
        whenever(venuePort.findAll()).thenReturn(listOf(venue, other))

        assertEquals(listOf(venue, other), service.listVenues())
    }

    @Test
    fun `an existing venue is returned`() {
        whenever(venuePort.findById(venueId)).thenReturn(venue)

        assertEquals(venue, service.getVenue(venueId))
    }

    @Test
    fun `a missing venue is reported as not found`() {
        whenever(venuePort.findById(venueId)).thenReturn(null)

        assertFailsWith<VenueNotFoundException> { service.getVenue(venueId) }
    }
}
