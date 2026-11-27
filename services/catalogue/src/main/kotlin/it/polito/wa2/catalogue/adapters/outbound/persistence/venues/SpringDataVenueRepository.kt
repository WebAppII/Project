package it.polito.wa2.catalogue.adapters.outbound.persistence.venues

import org.springframework.data.jpa.repository.JpaRepository

/** Spring Data JPA repository for [VenueEntity]. */
interface SpringDataVenueRepository : JpaRepository<VenueEntity, String> {

    /** All venues in venue id order (`GET /venues`), served by the primary key index. */
    fun findAllByOrderByVenueIdAsc(): List<VenueEntity>
}
