package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.TestcontainersConfiguration
import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.events.EventCommandService
import it.polito.wa2.catalogue.application.ports.outbound.EventPort
import it.polito.wa2.catalogue.application.ports.outbound.SeatingPlanPort
import it.polito.wa2.catalogue.application.ports.outbound.SessionPort
import it.polito.wa2.catalogue.application.ports.outbound.VenuePort
import it.polito.wa2.catalogue.application.seatingplans.SeatingPlanCommandService
import it.polito.wa2.catalogue.application.sessions.SessionCommandService
import it.polito.wa2.catalogue.application.venues.VenueCommandService
import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventNotFoundException
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.Money
import it.polito.wa2.catalogue.domain.sessions.PriceTier
import it.polito.wa2.catalogue.domain.sessions.SeatPrice
import it.polito.wa2.catalogue.domain.sessions.SessionConfiguration
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.SessionNotFoundException
import it.polito.wa2.catalogue.domain.sessions.SessionPageKey
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.VenueNotFoundException
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import java.time.Instant
import java.time.OffsetDateTime
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.springframework.boot.test.context.SpringBootTest
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.context.annotation.Import
import org.springframework.test.annotation.Rollback
import org.springframework.transaction.annotation.Transactional

@SpringBootTest
@Import(TestcontainersConfiguration::class)
@Transactional
@Rollback
class CataloguePersistenceIntegrationTest @Autowired constructor(
    private val eventCommands: EventCommandService,
    private val venueCommands: VenueCommandService,
    private val seatingPlanCommands: SeatingPlanCommandService,
    private val sessionCommands: SessionCommandService,
    private val eventPort: EventPort,
    private val venuePort: VenuePort,
    private val seatingPlanPort: SeatingPlanPort,
    private val sessionPort: SessionPort
) {
    @Test
    fun `persisted catalogue aggregates can be reloaded with their associations`() {
        val caller = Caller("integration-${UUID.randomUUID()}", false)
        val eventResult = eventCommands.createEvent(
            caller,
            UUID.randomUUID().toString(),
            EventDetails("Integration screening", "Persistence test", EventPublicationState.PUBLISHED)
        )
        val event = eventResult.value
        val venueResult = venueCommands.createVenue(
            caller,
            UUID.randomUUID().toString(),
            VenueDetails("Integration hall", "Turin", "Europe/Rome")
        )
        val venue = venueResult.value
        val seats = listOf(
            PlanSeat("seat-a", "Main", "A", "1"),
            PlanSeat("seat-b", "Main", "A", "2")
        )
        val plan = seatingPlanCommands.createSeatingPlan(
            caller,
            venue.venueId,
            UUID.randomUUID().toString(),
            "Integration plan",
            seats
        ).value
        val configuration = SessionConfiguration(
            venueId = venue.venueId,
            planId = plan.planId,
            startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
            endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
            salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
            salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
            priceTiers = listOf(PriceTier("standard", "Standard", Money.parseEur("12.00"))),
            seatPrices = seats.map { SeatPrice(it.seatId, "standard") }
        )
        val key = UUID.randomUUID().toString()
        val created = sessionCommands.createSession(caller, event.eventId, key, configuration)
        val replay = sessionCommands.createSession(caller, event.eventId, key, configuration)

        assertTrue(replay.replayed)
        assertEquals(created.value.sessionId, replay.value.sessionId)
        assertEquals(event, eventPort.findById(event.eventId))
        assertEquals(venue, venuePort.findById(venue.venueId))
        assertNull(eventPort.findById(EventId("missing")))
        assertNull(eventPort.findPublicationState(EventId("missing")))
        assertEquals(EventPublicationState.PUBLISHED, eventPort.findPublicationState(event.eventId))
        assertTrue(eventPort.findPublishedAfter(event.eventId, 10).none { it.eventId == event.eventId })
        assertEquals(seats, seatingPlanPort.findSeats(plan.planId))
        assertNull(seatingPlanPort.findById(PlanId("missing")))
        assertEquals(created.value, sessionPort.findById(created.value.sessionId))
        assertTrue(venuePort.findAll().any { it.venueId == venue.venueId })
        assertNull(venuePort.findById(VenueId("missing")))
        assertEquals(listOf(plan), seatingPlanPort.findByVenue(venue.venueId))
        assertTrue(seatingPlanPort.findByVenue(VenueId("missing")).isEmpty())
        assertTrue(seatingPlanPort.findSeats(PlanId("missing")).isEmpty())
        assertEquals(2L, seatingPlanPort.nextVersion(venue.venueId))
        assertTrue(eventPort.findPublishedAfter(null, 10).any { it.eventId == event.eventId })
        assertEquals(SessionId(created.value.sessionId.value), sessionPort.findByEventAndStateAfter(
            event.eventId,
            created.value.state,
            null,
            10
        ).single().sessionId)
        val updatedVenue = venuePort.save(venue.copy(details = venue.details.copy(name = "Updated hall")))
        assertEquals("Updated hall", updatedVenue.details.name)
        assertFailsWith<ConcurrentModificationException> { venuePort.save(venue) }
        assertFailsWith<VenueNotFoundException> {
            venuePort.save(venue.copy(venueId = VenueId("missing")))
        }

        val updatedEvent = eventPort.save(
            event.copy(details = event.details.copy(publicationState = EventPublicationState.ARCHIVED))
        )
        assertEquals(EventPublicationState.ARCHIVED, updatedEvent.details.publicationState)
        assertFailsWith<ConcurrentModificationException> { eventPort.save(event) }
        assertFailsWith<EventNotFoundException> {
            eventPort.save(event.copy(eventId = EventId("missing")))
        }
        assertNull(sessionPort.findById(SessionId("missing")))
        assertTrue(
            sessionPort.findByEventAndStateAfter(event.eventId, SessionStatus.READY, null, 10).isEmpty()
        )
        assertTrue(
            sessionPort.findByEventAndStateAfter(
                event.eventId,
                SessionStatus.DRAFT,
                SessionPageKey(created.value.startsAt, created.value.sessionId),
                10
            ).isEmpty()
        )

        val provisioning = sessionPort.save(created.value.startProvisioning())
        assertEquals(SessionStatus.PROVISIONING, provisioning.state)
        assertTrue(provisioning.version > created.value.version)
        assertFailsWith<ConcurrentModificationException> {
            sessionPort.save(created.value)
        }

        val repriced = provisioning.copy(
            priceTiers = listOf(PriceTier("premium", "Premium", Money.parseEur("18.00"))),
            seatPrices = listOf(SeatPrice("seat-a", "premium"), SeatPrice("seat-b", "premium"))
        )
        val persistedReprice = sessionPort.save(repriced)
        assertEquals(listOf("premium"), persistedReprice.priceTiers.map { it.priceTierId })
        assertEquals(2, persistedReprice.seatPrices.size)
        assertFailsWith<SessionNotFoundException> {
            sessionPort.save(created.value.copy(sessionId = SessionId("missing")))
        }
    }
}
