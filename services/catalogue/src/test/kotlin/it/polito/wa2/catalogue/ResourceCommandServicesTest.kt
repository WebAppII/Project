package it.polito.wa2.catalogue

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.application.ForbiddenOperationException
import it.polito.wa2.catalogue.common.application.KEY
import it.polito.wa2.catalogue.common.application.administrator
import it.polito.wa2.catalogue.common.application.commandRunner
import it.polito.wa2.catalogue.common.application.createdIds
import it.polito.wa2.catalogue.common.application.event
import it.polito.wa2.catalogue.common.application.eventDetails
import it.polito.wa2.catalogue.common.application.eventId
import it.polito.wa2.catalogue.common.application.inTransaction
import it.polito.wa2.catalogue.common.application.organiser
import it.polito.wa2.catalogue.common.application.owner
import it.polito.wa2.catalogue.common.application.plan
import it.polito.wa2.catalogue.common.application.planId
import it.polito.wa2.catalogue.common.application.seat
import it.polito.wa2.catalogue.common.application.stranger
import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.application.venueId
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.events.application.EventCommandService
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.NewEvent
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.events.domain.InvalidEventStateTransitionException
import it.polito.wa2.catalogue.seatingplans.application.SeatingPlanCommandService
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.venues.application.VenueCommandService
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertSame
import kotlin.test.assertTrue
import org.junit.jupiter.api.Nested
import org.mockito.kotlin.any
import org.mockito.kotlin.mock
import org.mockito.kotlin.never
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever

/**
 * Commands on events, venues and seating plans (L21 Part 02): queries of the ports are stubbed, the real
 * service logic runs, and only a command that is the point of the test is verified.
 */
class ResourceCommandServicesTest {

    @Test
    fun `the owner of a resource can manage it`() {
        assertTrue(owner.canManage(organiser))
    }

    @Test
    fun `an administrator can manage the resources of anyone`() {
        assertTrue(administrator.canManage(organiser))
    }

    @Test
    fun `another organiser is refused`() {
        assertFalse(stranger.canManage(organiser))
        assertFailsWith<ForbiddenOperationException> { stranger.ensureCanManage(organiser) { "event" } }
    }

    @Test
    fun `the visibility of a resource is evaluated only for a caller who cannot manage it`() {
        owner.ensureCanManage(organiser, publiclyVisible = { error("must not be evaluated") }, notFound = { error("unused") }) { "event" }

        assertFailsWith<EventNotFoundException> {
            stranger.ensureCanManage(organiser, publiclyVisible = { false }, notFound = { EventNotFoundException(eventId) }) { "event" }
        }
        assertFailsWith<ForbiddenOperationException> {
            stranger.ensureCanManage(organiser, publiclyVisible = { true }, notFound = { EventNotFoundException(eventId) }) { "event" }
        }
    }

    @Test
    fun `a caller needs a non-blank identity`() {
        assertFailsWith<IllegalArgumentException> { Caller(" ", false) }
    }

    @Nested
    inner class Events {
        private val events = mock<EventPort>().also {
            whenever(it.create(any())).thenAnswer { call -> call.getArgument(0) }
            whenever(it.save(any())).thenAnswer { call -> call.getArgument(0) }
            whenever(it.findById(eventId)).thenReturn(event)
        }
        private val service = EventCommandService(events, createdIds, commandRunner())

        @Test
        fun `a created event gets a generated id, belongs to the caller and is a draft`() {
            val created = inTransaction { service.createEvent(owner, KEY, NewEvent("Film", "Description")) }

            assertEquals(EventId("evt-created"), created.value.eventId)
            assertEquals(organiser, created.value.organiserId)
            assertEquals(EventPublicationState.DRAFT, created.value.details.publicationState)
            assertFalse(created.replayed)
        }

        @Test
        fun `replacing an event with the same details does not write it`() {
            val replaced = service.replaceEvent(owner, eventId, 1, eventDetails)

            assertSame(event, replaced)
            verify(events, never()).save(any())
        }

        @Test
        fun `replacing an event with new details stores them`() {
            val archived = eventDetails.copy(publicationState = EventPublicationState.ARCHIVED)

            val replaced = service.replaceEvent(owner, eventId, 1, archived)

            assertEquals(EventPublicationState.ARCHIVED, replaced.details.publicationState)
        }

        @Test
        fun `replacing an unknown event is not found`() {
            assertFailsWith<EventNotFoundException> { service.replaceEvent(owner, EventId("missing"), 1, eventDetails) }
        }

        @Test
        fun `another organiser cannot replace a published event`() {
            assertFailsWith<ForbiddenOperationException> { service.replaceEvent(stranger, eventId, 1, eventDetails) }
        }

        @Test
        fun `to another organiser an event that is not published does not exist`() {
            val draft = event.copy(details = eventDetails.copy(publicationState = EventPublicationState.DRAFT))
            whenever(events.findById(eventId)).thenReturn(draft)

            // Checked before the version: a 412 would reveal the private event as well
            assertFailsWith<EventNotFoundException> { service.replaceEvent(stranger, eventId, 99, eventDetails) }
            verify(events, never()).save(any())
        }

        @Test
        fun `an administrator can replace the draft event of anyone`() {
            val draft = event.copy(details = eventDetails.copy(publicationState = EventPublicationState.DRAFT))
            whenever(events.findById(eventId)).thenReturn(draft)

            assertEquals(EventPublicationState.PUBLISHED, service.replaceEvent(administrator, eventId, 1, eventDetails).details.publicationState)
        }

        @Test
        fun `a publication state move the domain forbids is refused`() {
            val backToDraft = eventDetails.copy(publicationState = EventPublicationState.DRAFT)

            assertFailsWith<InvalidEventStateTransitionException> { service.replaceEvent(owner, eventId, 1, backToDraft) }
        }

        @Test
        fun `replacing an event from a stale version is refused`() {
            assertFailsWith<ConcurrentModificationException> { service.replaceEvent(owner, eventId, 2, eventDetails) }
        }
    }

    @Nested
    inner class Venues {
        private val venues = mock<VenuePort>().also {
            whenever(it.create(any())).thenAnswer { call -> call.getArgument(0) }
            whenever(it.save(any())).thenAnswer { call -> call.getArgument(0) }
            whenever(it.findById(venueId)).thenReturn(venue)
        }
        private val service = VenueCommandService(venues, createdIds, commandRunner())
        private val renamed = venue.details.copy(name = "New Hall")

        @Test
        fun `a created venue gets a generated id`() {
            val created = inTransaction { service.createVenue(owner, KEY, venue.details) }

            assertEquals(VenueId("ven-created"), created.value.venueId)
        }

        @Test
        fun `replacing a venue with the same details returns it unchanged`() {
            assertSame(venue, service.replaceVenue(owner, venueId, 1, venue.details))
        }

        @Test
        fun `replacing a venue with new details stores them`() {
            assertEquals("New Hall", service.replaceVenue(owner, venueId, 1, renamed).details.name)
        }

        @Test
        fun `replacing an unknown venue is not found`() {
            assertFailsWith<VenueNotFoundException> { service.replaceVenue(owner, VenueId("missing"), 1, renamed) }
        }

        @Test
        fun `another organiser cannot replace a venue`() {
            assertFailsWith<ForbiddenOperationException> { service.replaceVenue(stranger, venueId, 1, renamed) }
        }

        @Test
        fun `replacing a venue from a stale version is refused`() {
            assertFailsWith<ConcurrentModificationException> { service.replaceVenue(owner, venueId, 2, renamed) }
        }
    }

    @Nested
    inner class SeatingPlans {
        private val venues = mock<VenuePort>().also { whenever(it.findById(venueId)).thenReturn(venue) }
        private val plans = mock<SeatingPlanPort>().also {
            whenever(it.nextVersion(venueId)).thenReturn(2)
            whenever(it.create(any())).thenAnswer { call -> call.getArgument(0) }
        }
        private val service = SeatingPlanCommandService(venues, plans, createdIds, commandRunner())

        @Test
        fun `a created plan gets a generated id and the next version of its venue`() {
            val created = inTransaction { service.createSeatingPlan(owner, venueId, KEY, "Main", listOf(seat)) }

            assertEquals("plan-created", created.value.planId.value)
            assertEquals(2, created.value.version)
        }

        @Test
        fun `a plan for an unknown venue is not found`() {
            assertFailsWith<VenueNotFoundException> {
                inTransaction { service.createSeatingPlan(owner, VenueId("missing"), KEY, "Main", listOf(seat)) }
            }
        }

        @Test
        fun `another organiser cannot create a plan for a venue`() {
            assertFailsWith<ForbiddenOperationException> {
                inTransaction { service.createSeatingPlan(stranger, venueId, KEY, "Main", listOf(seat)) }
            }
        }
    }
}
