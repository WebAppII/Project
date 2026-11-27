package it.polito.wa2.catalogue.adapters.outbound.persistence.events

import it.polito.wa2.catalogue.domain.events.EventPublicationState
import org.springframework.data.domain.Limit
import org.springframework.data.jpa.repository.JpaRepository
import org.springframework.data.jpa.repository.Query
import org.springframework.data.repository.query.Param

/** Spring Data JPA repository for [EventEntity]. */
interface SpringDataEventRepository : JpaRepository<EventEntity, String> {

    /** First page of the events in [state], in event id order (`GET /events`). */
    @Query("select e from EventEntity e where e.publicationState = :state order by e.eventId")
    fun findFirstPage(@Param("state") state: EventPublicationState, limit: Limit): List<EventEntity>

    /**
     * Keyset page of the events in [state] after [afterEventId]: the database seeks on the index
     * `idx_events_published_by_id`, so every page costs the same as the first one (L18).
     */
    @Query(
        """
        select e from EventEntity e
        where e.publicationState = :state and e.eventId > :afterEventId
        order by e.eventId
        """
    )
    fun findPageAfter(
        @Param("state") state: EventPublicationState,
        @Param("afterEventId") afterEventId: String,
        limit: Limit
    ): List<EventEntity>
}
