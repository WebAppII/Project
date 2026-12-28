package it.polito.wa2.catalogue.venues.application

import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.application.venueId
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.Venue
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
    fun `a page of venues keeps the order of the port and ends without a next key`() {
        // Arrange
        val other = venue.copy(venueId = VenueId("venue-2"))
        whenever(venuePort.findAfter(null, 3)).thenReturn(listOf(venue, other))

        // Act
        val actualValue = service.listVenues(after = null, limit = 2)

        // Assert
        assertEquals(Page<Venue, VenueId>(listOf(venue, other), null), actualValue)
    }

    @Test
    fun `the extra venue fetched past the limit becomes the key of the next page`() {
        // Arrange
        val second = venue.copy(venueId = VenueId("venue-2"))

        // Act
        val third = venue.copy(venueId = VenueId("venue-3"))
        whenever(venuePort.findAfter(venueId, 3)).thenReturn(listOf(venue, second, third))

        // Assert
        assertEquals(Page(listOf(venue, second), second.venueId), service.listVenues(after = venueId, limit = 2))
    }

    @Test
    fun `an existing venue is returned`() {
        // Arrange
        whenever(venuePort.findById(venueId)).thenReturn(venue)

        // Act
        val actualValue = service.getVenue(venueId)

        // Assert
        assertEquals(venue, actualValue)
    }

    @Test
    fun `a missing venue is reported as not found`() {
        // Arrange
        whenever(venuePort.findById(venueId)).thenReturn(null)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { service.getVenue(venueId) }

        // Assert
        assertFailsWith<VenueNotFoundException>(block = actionUnderTest)
    }
}
