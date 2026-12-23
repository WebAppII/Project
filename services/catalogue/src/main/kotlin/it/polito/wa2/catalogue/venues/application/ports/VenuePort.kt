package it.polito.wa2.catalogue.venues.application.ports

import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.domain.Venue

/**
 * Outbound persistence port for [Venue] aggregates.
 */
interface VenuePort {
    /** Finds a venue by [venueId], or returns `null` if it does not exist. */
    fun findById(venueId: VenueId): Venue?

    /**
     * Returns at most [limit] venues ordered by venue id, starting strictly after [after]
     * (from the first one when `null`).
     */
    fun findAfter(
        after: VenueId?,
        limit: Int,
    ): List<Venue>

    /** Inserts a new venue and returns it as stored. */
    fun create(venue: Venue): Venue

    /**
     * Saves a venue whose [Venue.version] must match the stored version.
     * Returns the stored venue, with a new version if its details changed.
     * Throws `ConcurrentModificationException` if the versions differ.
     */
    fun save(venue: Venue): Venue
}
