package it.polito.wa2.catalogue.adapters.outbound.persistence

import it.polito.wa2.catalogue.adapters.outbound.persistence.events.EventEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.events.JpaEventAdapter
import it.polito.wa2.catalogue.adapters.outbound.persistence.events.SpringDataEventRepository
import it.polito.wa2.catalogue.adapters.outbound.persistence.venues.JpaVenueAdapter
import it.polito.wa2.catalogue.adapters.outbound.persistence.venues.SpringDataVenueRepository
import it.polito.wa2.catalogue.adapters.outbound.persistence.venues.VenueEntity
import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import jakarta.persistence.EntityManager
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertFailsWith
import org.mockito.kotlin.any
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import org.springframework.orm.ObjectOptimisticLockingFailureException

class OptimisticLockAdapterTest {
    @Test
    fun `event and venue adapters translate database optimistic lock races`() {
        val event = Event.create(
            EventId("event"),
            OrganiserId("organiser"),
            EventDetails("Film", "Description", EventPublicationState.PUBLISHED)
        )
        val eventRepository = mock<SpringDataEventRepository>()
        whenever(eventRepository.findById(event.eventId.value)).thenReturn(Optional.of(EventEntity.of(event)))
        whenever(eventRepository.saveAndFlush(any<EventEntity>()))
            .thenThrow(mock<ObjectOptimisticLockingFailureException>())
        val eventAdapter = JpaEventAdapter(eventRepository, mock<EntityManager>())
        assertFailsWith<ConcurrentModificationException> { eventAdapter.save(event) }

        val venue = Venue.create(
            VenueId("venue"),
            OrganiserId("organiser"),
            VenueDetails("Hall", "Turin", "Europe/Rome")
        )
        val venueRepository = mock<SpringDataVenueRepository>()
        whenever(venueRepository.findById(venue.venueId.value)).thenReturn(Optional.of(VenueEntity.of(venue)))
        whenever(venueRepository.saveAndFlush(any<VenueEntity>()))
            .thenThrow(mock<ObjectOptimisticLockingFailureException>())
        val venueAdapter = JpaVenueAdapter(venueRepository, mock<EntityManager>())
        assertFailsWith<ConcurrentModificationException> { venueAdapter.save(venue) }
    }
}
