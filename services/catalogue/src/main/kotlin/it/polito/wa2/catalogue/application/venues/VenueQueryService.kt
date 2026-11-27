package it.polito.wa2.catalogue.application.venues

import it.polito.wa2.catalogue.application.ports.outbound.VenuePort
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueNotFoundException
import org.springframework.stereotype.Service
import org.springframework.transaction.annotation.Transactional

/**
 * Application service for the read side of venues. Venue details are public.
 */
@Service
class VenueQueryService(
    private val venuePort: VenuePort
) {

    /** Returns all venues ordered by venue id, or an empty list if there are none. */
    @Transactional(readOnly = true)
    fun listVenues(): List<Venue> = venuePort.findAll()

    /** Returns [venueId] or throws [VenueNotFoundException] if it does not exist. */
    @Transactional(readOnly = true)
    fun getVenue(venueId: VenueId): Venue =
        venuePort.findById(venueId) ?: throw VenueNotFoundException(venueId)
}
