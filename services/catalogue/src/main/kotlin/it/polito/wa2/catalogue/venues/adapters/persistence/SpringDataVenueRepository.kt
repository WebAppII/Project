package it.polito.wa2.catalogue.venues.adapters.persistence

import org.springframework.data.jpa.repository.JpaRepository

/** Spring Data JPA repository for [VenueEntity]. */
interface SpringDataVenueRepository : JpaRepository<VenueEntity, String> {
    /**
     * Returns all venues ordered by venue ID for `GET /venues`.
     */
    fun findAllByOrderByVenueIdAsc(): List<VenueEntity>
}
