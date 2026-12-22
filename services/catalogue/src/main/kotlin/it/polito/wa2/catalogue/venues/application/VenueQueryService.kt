package it.polito.wa2.catalogue.venues.application

import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service handling read-only queries for venues. Venues are public catalogue data, so the
 * results never depend on the caller.
 */
@Service
class VenueQueryService(
    private val venuePort: VenuePort
) {
    /**
     * Returns the page of venues that follows [after] in venue id order, with at most [limit] items
     * (an empty page if there are none).
     */
    @Transactional(readOnly = true)
    fun listVenues(after: VenueId?, limit: Int): Page<Venue, VenueId> {
        val rows = venuePort.findAfter(after, limit + 1)
        return Page.fromLookahead(rows, limit) { it.venueId }
    }

    /** Returns the venue [venueId], or throws [VenueNotFoundException] (HTTP 404) if it does not exist. */
    @Transactional(readOnly = true)
    fun getVenue(venueId: VenueId): Venue = venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
}
