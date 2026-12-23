package it.polito.wa2.catalogue.common.application

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.common.application.ports.IdGenerator
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.idempotency.application.IdempotencyRetentionService
import it.polito.wa2.catalogue.idempotency.application.IdempotentCommandRunner
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyPort
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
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
internal val seat = PlanSeat(SeatId("seat-1"), "Main", "A", "1")
internal val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))
internal val eventDetails = EventDetails("Film", "Description", EventPublicationState.PUBLISHED)
internal val event = Event(eventId, organiser, eventDetails, version = 1)
internal val configuration = SessionConfiguration(
    venueId = venueId,
    planId = planId,
    startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
    endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
    salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
    salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
    priceTiers = listOf(PriceTier(PriceTierId("tier-1"), "Standard", Money.parseEur("12.00"))),
    seatPrices = listOf(SeatPrice(seat.seatId, PriceTierId("tier-1")))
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
