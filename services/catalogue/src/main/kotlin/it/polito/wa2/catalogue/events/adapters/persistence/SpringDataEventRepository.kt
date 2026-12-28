package it.polito.wa2.catalogue.events.adapters.persistence

import it.polito.wa2.catalogue.events.domain.EventPublicationState
import org.springframework.data.domain.Limit
import org.springframework.data.jpa.repository.JpaRepository
import org.springframework.data.jpa.repository.Query
import org.springframework.data.repository.query.Param

/** Spring Data JPA repository for [EventEntity]. */
interface SpringDataEventRepository : JpaRepository<EventEntity, String> {
    /** First page of the events in [state], in event id order (`GET /events`). */
    @Query("select e from EventEntity e where e.publicationState = :state order by e.eventId")
    fun findFirstPage(
        @Param("state") state: EventPublicationState,
        limit: Limit,
    ): List<EventEntity>

    /**
     * Reads the next keyset page of events in [state], ordered by event ID.
     * The query uses [afterEventId] as a lower bound and avoids OFFSET (L18).
     */
    @Query(
        """
        select e from EventEntity e
        where e.publicationState = :state and e.eventId > :afterEventId
        order by e.eventId
        """,
    )
    fun findPageAfter(
        @Param("state") state: EventPublicationState,
        @Param("afterEventId") afterEventId: String,
        limit: Limit,
    ): List<EventEntity>
}
