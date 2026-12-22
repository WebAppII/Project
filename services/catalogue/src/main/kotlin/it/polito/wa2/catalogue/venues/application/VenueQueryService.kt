package it.polito.wa2.catalogue.venues.application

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
    /** Returns every venue ordered by venue id, or an empty list if there are none. */
    @Transactional(readOnly = true)
    fun listVenues(): List<Venue> = venuePort.findAll()

    /** Returns the venue [venueId], or throws [VenueNotFoundException] (HTTP 404) if it does not exist. */
    @Transactional(readOnly = true)
    fun getVenue(venueId: VenueId): Venue = venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
}
