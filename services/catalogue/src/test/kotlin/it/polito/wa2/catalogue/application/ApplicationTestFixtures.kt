package it.polito.wa2.catalogue.application

import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.idempotency.IdempotencyRetentionService
import it.polito.wa2.catalogue.application.idempotency.IdempotentCommandRunner
import it.polito.wa2.catalogue.application.ports.outbound.IdGenerator
import it.polito.wa2.catalogue.application.ports.outbound.IdempotencyPort
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.Money
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.PriceTier
import it.polito.wa2.catalogue.domain.sessions.SeatPrice
import it.polito.wa2.catalogue.domain.sessions.Session
import it.polito.wa2.catalogue.domain.sessions.SessionConfiguration
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import java.time.Clock
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneOffset
import org.mockito.kotlin.mock
import org.springframework.transaction.support.TransactionSynchronizationManager

/*
 * Named, canonical instances shared by the unit tests of the application services (object mother, L22 slide 50).
 * Every test overrides only what its scenario is about, e.g. `venue.copy(organiserId = ...)`.
 */

internal val organiser = OrganiserId("organiser-1")
internal val owner = Caller(organiser.value, false)
internal val stranger = Caller("other", false)
internal val administrator = Caller("admin", true)

internal val venueId = VenueId("venue-1")
internal val planId = PlanId("plan-1")
internal val eventId = EventId("event-1")
internal val sessionId = SessionId("session-1")

internal val venue = Venue.create(venueId, organiser, VenueDetails("Hall", "Turin", "Europe/Rome"))
internal val seat = PlanSeat("seat-1", "Main", "A", "1")
internal val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))
internal val eventDetails = EventDetails("Film", "Description", EventPublicationState.PUBLISHED)
internal val event = Event.create(eventId, organiser, eventDetails)
internal val configuration = SessionConfiguration(
    venueId = venueId,
    planId = planId,
    startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
    endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
    salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
    salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
    priceTiers = listOf(PriceTier("tier-1", "Standard", Money.parseEur("12.00"))),
    seatPrices = listOf(SeatPrice(seat.seatId, "tier-1"))
)
internal val draftSession: Session = Session.createDraft(sessionId, eventId, organiser, configuration, venue, plan)

/** Predictable identifiers: `evt-created`, `ven-created`, ... */
internal val createdIds = IdGenerator { "$it-created" }
internal val fixedClock: Clock = Clock.fixed(Instant.parse("2026-06-01T00:00:00Z"), ZoneOffset.UTC)
internal val properties = CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))

/** Idempotency-Key of the requests: one value is enough, since the idempotency store is a test double. */
internal const val KEY = "00000000-0000-0000-0000-000000000001"

internal fun commandRunner(port: IdempotencyPort = mock()) =
    IdempotentCommandRunner(port, IdempotencyRetentionService(port, fixedClock, properties))

/** Runs [block] as if inside a transaction, as the idempotent commands require. */
internal fun <T> inTransaction(block: () -> T): T {
    TransactionSynchronizationManager.setActualTransactionActive(true)
    return try {
        block()
    } finally {
        TransactionSynchronizationManager.clear()
    }
}
