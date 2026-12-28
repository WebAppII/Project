package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.sessions.domain.restoredWith
import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.sessions.application.SessionCommandService
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import java.time.Instant
import java.time.OffsetDateTime
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.springframework.beans.factory.annotation.Autowired

/**
 * Mapping of the catalogue aggregates on the migrated schema: what is stored is read back unchanged,
 * absent rows are reported as absent, stale or unknown aggregates are refused, and published events
 * are paged by keyset (L17, L18). Every test commits its own data (L22 slide 49).
 */
class CataloguePersistenceIntegrationTest : PostgresIntegrationTest() {

    @Autowired
    private lateinit var sessionCommands: SessionCommandService

    // ---------------------------------------------------------------- round trips

    @Test
    fun `a stored event is read back unchanged with its publication state`() {
        // Arrange
        val event = anEvent()

        // Act
        val actualValue = inTx { eventPort.findById(event.eventId) }

        // Assert
        assertEquals(event, actualValue)
        assertEquals(EventPublicationState.PUBLISHED, inTx { eventPort.findPublicationState(event.eventId) })
    }

    @Test
    fun `a stored venue is read back unchanged and listed right after the key before it`() {
        // Arrange
        val venue = aVenue()

        // Act
        val actualValue = inTx { venuePort.findById(venue.venueId) }

        // Assert
        assertEquals(venue, actualValue)
        // The id with its last character dropped sorts right before it, and no other venue shares that prefix
        assertEquals(listOf(venue), inTx { venuePort.findAfter(VenueId(venue.venueId.value.dropLast(1)), 1) })
    }

    @Test
    fun `a stored seating plan is read back with its seats in seat id order`() {
        // Arrange
        val venue = aVenue()
        val plan = aPlan(venue, seats("b1", "a1"))

        // Act
        val actualValue = inTx { seatingPlanPort.findById(plan.planId) }

        // Assert
        assertEquals(plan, actualValue)
        assertEquals(listOf("a1", "b1"), inTx { seatingPlanPort.findSeats(plan.planId) }.map { it.seatId.value })
        assertEquals(listOf(plan), inTx { seatingPlanPort.findByVenue(venue.venueId, afterVersion = null, limit = 10) })
    }

    @Test
    fun `a stored session is read back unchanged with its pricing`() {
        // Arrange
        val venue = aVenue()
        val session = aSession(anEvent(), venue, aPlan(venue))

        // Act
        val actualValue = inTx { sessionPort.findById(session.sessionId) }

        // Assert
        assertEquals(session, actualValue)
    }

    @Test
    fun `seating plan versions are sequential within a venue`() {
        // Arrange
        val venue = aVenue()

        // Act
        val versions = listOf(aPlan(venue), aPlan(venue)).map { it.version }

        // Assert
        assertEquals(listOf(1L, 2L), versions)
        assertEquals(3L, inTx { seatingPlanPort.nextVersion(venue.venueId) })
    }

    // ---------------------------------------------------------------- absent rows

    @Test
    fun `unknown identifiers are reported as absent`() {
        // Arrange (inline inputs or shared fixtures)

        inTx {

            // Act
            val actualValue = eventPort.findById(EventId(uniqueId("evt")))

            // Assert
            assertNull(actualValue)
            assertNull(eventPort.findPublicationState(EventId(uniqueId("evt"))))
            assertNull(venuePort.findById(VenueId(uniqueId("ven"))))
            assertNull(seatingPlanPort.findById(PlanId(uniqueId("plan"))))
            assertTrue(seatingPlanPort.findSeats(PlanId(uniqueId("plan"))).isEmpty())
            assertTrue(seatingPlanPort.findByVenue(VenueId(uniqueId("ven")), afterVersion = null, limit = 10).isEmpty())
            assertNull(sessionPort.findById(SessionId(uniqueId("ses"))))
        }
    }

    // ---------------------------------------------------------------- refused writes

    @Test
    fun `saving an event from a stale version is refused`() {
        // Arrange
        val event = anEvent(title = "Original")
        inTx { eventPort.save(event.copy(details = event.details.copy(title = "Updated"))) }

        // Act
        val actionUnderTest: () -> Unit = { inTx { eventPort.save(event) } }

        // Assert
        assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
    }

    @Test
    fun `saving a venue from a stale version is refused`() {
        // Arrange
        val venue = aVenue()
        inTx { venuePort.save(venue.copy(details = venue.details.copy(name = "Updated hall"))) }

        // Act
        val actionUnderTest: () -> Unit = { inTx { venuePort.save(venue) } }

        // Assert
        assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
    }

    @Test
    fun `saving a session from a stale version is refused`() {
        // Arrange
        val venue = aVenue()
        val session = aSession(anEvent(), venue, aPlan(venue))
        inTx { sessionPort.save(session.startProvisioning()) }

        // Act
        val actionUnderTest: () -> Unit = { inTx { sessionPort.save(session) } }

        // Assert
        assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
    }

    @Test
    fun `saving an aggregate that does not exist is reported as not found`() {
        // Arrange
        val venue = aVenue()
        val event = anEvent()
        val session = aSession(event, venue, aPlan(venue))

        // Act
        val actionUnderTest: () -> Unit = {
            inTx { eventPort.save(event.copy(eventId = EventId(uniqueId("evt")))) }
        }

        // Assert
        assertFailsWith<EventNotFoundException>(block = actionUnderTest)

        // Act
        val actionUnderTest2: () -> Unit = {
            inTx { venuePort.save(venue.copy(venueId = VenueId(uniqueId("ven")))) }
        }

        // Assert
        assertFailsWith<VenueNotFoundException>(block = actionUnderTest2)

        // Act
        val actionUnderTest3: () -> Unit = {
            inTx { sessionPort.save(session.restoredWith(sessionId = SessionId(uniqueId("ses")))) }
        }

        // Assert
        assertFailsWith<SessionNotFoundException>(block = actionUnderTest3)
    }

    // ---------------------------------------------------------------- keyset pagination of events

    @Test
    fun `walking the published event pages returns every published event once in id order`() {
        // Arrange
        val prefix = uniqueId("evt")
        listOf("c", "a", "d", "b").forEach { suffix ->
            val state = if (suffix == "d") EventPublicationState.DRAFT else EventPublicationState.PUBLISHED
            inTx {
                eventPort.create(Event(EventId("$prefix-$suffix"), organiser, EventDetails("Film", "-", state), version = 1))
            }
        }

        // Act
        val pages = generateSequence(inTx { eventPort.findPublishedAfter(null, PAGE_SIZE) }) { previous ->
            if (previous.size < PAGE_SIZE) null
            else inTx { eventPort.findPublishedAfter(previous.last().eventId, PAGE_SIZE) }
        }.toList()

        // Other tests share the database: only the events of this test are compared

        // Assert
        assertEquals(
            listOf("$prefix-a", "$prefix-b", "$prefix-c"),
            pages.flatten().map { it.eventId.value }.filter { it.startsWith(prefix) }
        )
    }

    // ---------------------------------------------------------------- idempotent session creation

    @Test
    fun `a committed session creation is replayed to a later identical request`() {
        // Arrange
        val venue = aVenue()
        val plan = aPlan(venue)
        val event = anEvent()
        val caller = Caller(organiser.value, false)
        val (tiers, seatPrices) = standardPricing(plan)
        val configuration = SessionConfiguration(
            venueId = venue.venueId,
            planId = plan.planId,
            startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
            endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
            salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
            salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
            priceTiers = tiers,
            seatPrices = seatPrices
        )
        val key = UUID.randomUUID().toString()
        val created = sessionCommands.createSession(caller, event.eventId, key, configuration)

        // Act
        val replay = sessionCommands.createSession(caller, event.eventId, key, configuration)

        // Assert
        assertFalse(created.replayed)
        assertTrue(replay.replayed)
        assertEquals(created.value, replay.value)
        assertEquals(
            1L,
            jdbc.queryForObject("select count(*) from sessions where event_id = ?", Long::class.java, event.eventId.value)
        )
    }

    private companion object {
        const val PAGE_SIZE = 2
    }
}
