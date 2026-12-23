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
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = owner.canManage(organiser)

        // Assert
        assertTrue(actualValue)
    }

    @Test
    fun `an administrator can manage the resources of anyone`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = administrator.canManage(organiser)

        // Assert
        assertTrue(actualValue)
    }

    @Test
    fun `another organiser is refused`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = stranger.canManage(organiser)

        // Assert
        assertFalse(actualValue)

        // Act
        val actionUnderTest: () -> Unit = { stranger.ensureCanManage(organiser) { "event" } }

        // Assert
        assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
    }

    @Test
    fun `the visibility of a resource is evaluated only for a caller who cannot manage it`() {
        // Arrange
        owner.ensureCanManage(organiser, publiclyVisible = { error("must not be evaluated") }, notFound = { error("unused") }) { "event" }

        // Act
        val actionUnderTest: () -> Unit = {
            stranger.ensureCanManage(organiser, publiclyVisible = { false }, notFound = { EventNotFoundException(eventId) }) { "event" }
        }

        // Assert
        assertFailsWith<EventNotFoundException>(block = actionUnderTest)

        // Act
        val actionUnderTest2: () -> Unit = {
            stranger.ensureCanManage(organiser, publiclyVisible = { true }, notFound = { EventNotFoundException(eventId) }) { "event" }
        }

        // Assert
        assertFailsWith<ForbiddenOperationException>(block = actionUnderTest2)
    }

    @Test
    fun `a caller needs a non-blank identity`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Caller(" ", false) }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest)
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
            // Arrange (inline inputs or shared fixtures)

            // Act
            val created = inTransaction { service.createEvent(owner, KEY, NewEvent("Film", "Description")) }

            // Assert
            assertEquals(EventId("evt-created"), created.value.eventId)
            assertEquals(organiser, created.value.organiserId)
            assertEquals(EventPublicationState.DRAFT, created.value.details.publicationState)
            assertFalse(created.replayed)
        }

        @Test
        fun `replacing an event with the same details does not write it`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val replaced = service.replaceEvent(owner, eventId, 1, eventDetails)

            // Assert
            assertSame(event, replaced)
            verify(events, never()).save(any())
        }

        @Test
        fun `replacing an event with new details stores them`() {
            // Arrange
            val archived = eventDetails.copy(publicationState = EventPublicationState.ARCHIVED)

            // Act
            val replaced = service.replaceEvent(owner, eventId, 1, archived)

            // Assert
            assertEquals(EventPublicationState.ARCHIVED, replaced.details.publicationState)
        }

        @Test
        fun `replacing an unknown event is not found`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceEvent(owner, EventId("missing"), 1, eventDetails) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `another organiser cannot replace a published event`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceEvent(stranger, eventId, 1, eventDetails) }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }

        @Test
        fun `to another organiser an event that is not published does not exist`() {
            // Arrange
            val draft = event.copy(details = eventDetails.copy(publicationState = EventPublicationState.DRAFT))
            whenever(events.findById(eventId)).thenReturn(draft)

            // Checked before the version: a 412 would reveal the private event as well

            // Act
            val actionUnderTest: () -> Unit = { service.replaceEvent(stranger, eventId, 99, eventDetails) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest)
            verify(events, never()).save(any())
        }

        @Test
        fun `an administrator can replace the draft event of anyone`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val draft = event.copy(details = eventDetails.copy(publicationState = EventPublicationState.DRAFT))
            whenever(events.findById(eventId)).thenReturn(draft)

            // Assert
            assertEquals(EventPublicationState.PUBLISHED, service.replaceEvent(administrator, eventId, 1, eventDetails).details.publicationState)
        }

        @Test
        fun `a publication state move the domain forbids is refused`() {
            // Arrange
            val backToDraft = eventDetails.copy(publicationState = EventPublicationState.DRAFT)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceEvent(owner, eventId, 1, backToDraft) }

            // Assert
            assertFailsWith<InvalidEventStateTransitionException>(block = actionUnderTest)
        }

        @Test
        fun `replacing an event from a stale version is refused`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceEvent(owner, eventId, 2, eventDetails) }

            // Assert
            assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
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
            // Arrange (inline inputs or shared fixtures)

            // Act
            val created = inTransaction { service.createVenue(owner, KEY, venue.details) }

            // Assert
            assertEquals(VenueId("ven-created"), created.value.venueId)
        }

        @Test
        fun `replacing a venue with the same details returns it unchanged`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = service.replaceVenue(owner, venueId, 1, venue.details)

            // Assert
            assertSame(venue, actualValue)
        }

        @Test
        fun `replacing a venue with new details stores them`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = service.replaceVenue(owner, venueId, 1, renamed).details.name

            // Assert
            assertEquals("New Hall", actualValue)
        }

        @Test
        fun `replacing an unknown venue is not found`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceVenue(owner, VenueId("missing"), 1, renamed) }

            // Assert
            assertFailsWith<VenueNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `another organiser cannot replace a venue`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceVenue(stranger, venueId, 1, renamed) }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }

        @Test
        fun `replacing a venue from a stale version is refused`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceVenue(owner, venueId, 2, renamed) }

            // Assert
            assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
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
            // Arrange (inline inputs or shared fixtures)

            // Act
            val created = inTransaction { service.createSeatingPlan(owner, venueId, KEY, "Main", listOf(seat)) }

            // Assert
            assertEquals("plan-created", created.value.planId.value)
            assertEquals(2, created.value.version)
        }

        @Test
        fun `a plan for an unknown venue is not found`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actionUnderTest: () -> Unit = {
                inTransaction { service.createSeatingPlan(owner, VenueId("missing"), KEY, "Main", listOf(seat)) }
            }

            // Assert
            assertFailsWith<VenueNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `another organiser cannot create a plan for a venue`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actionUnderTest: () -> Unit = {
                inTransaction { service.createSeatingPlan(stranger, venueId, KEY, "Main", listOf(seat)) }
            }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }
    }
}
