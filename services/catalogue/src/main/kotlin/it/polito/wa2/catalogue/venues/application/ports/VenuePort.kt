package it.polito.wa2.catalogue.venues.application.ports

import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.domain.Venue

/**
 * Outbound persistence port for [Venue] aggregates.
 */
interface VenuePort {

    /** Finds a venue by [venueId], or returns `null` if it does not exist. */
    fun findById(venueId: VenueId): Venue?

    /** Returns all venues ordered by venue id. */
    fun findAll(): List<Venue>

    /** Inserts a new venue and returns it as stored. */
    fun create(venue: Venue): Venue

    /**
     * Persists the details of an existing venue, whose [Venue.version] must match the stored one,
     * and returns it with the advanced version. Throws `ConcurrentModificationException` otherwise.
     */
    fun save(venue: Venue): Venue
}
