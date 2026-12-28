package it.polito.wa2.catalogue.venues.adapters.persistence

import org.springframework.data.domain.Limit
import org.springframework.data.jpa.repository.JpaRepository
import org.springframework.data.jpa.repository.Query
import org.springframework.data.repository.query.Param

/** Spring Data JPA repository for [VenueEntity]. */
interface SpringDataVenueRepository : JpaRepository<VenueEntity, String> {
    /** First page of the venues, in venue id order (`GET /venues`). */
    @Query("select v from VenueEntity v order by v.venueId")
    fun findFirstPage(limit: Limit): List<VenueEntity>

    /**
     * Next keyset page of the venues, in venue id order: [afterVenueId] is the lower bound, so the primary key
     * index serves the seek and no OFFSET is needed (L18).
     */
    @Query("select v from VenueEntity v where v.venueId > :afterVenueId order by v.venueId")
    fun findPageAfter(
        @Param("afterVenueId") afterVenueId: String,
        limit: Limit,
    ): List<VenueEntity>
}
