package it.polito.wa2.catalogue.adapters.outbound.persistence.idempotency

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
import tools.jackson.databind.json.JsonMapper
import java.time.Instant
import java.time.OffsetDateTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith

class ResultSnapshotsTest {
    private val mapper = JsonMapper.builder().build()
    private val organiserId = OrganiserId("organiser")
    private val venue = Venue.create(VenueId("venue"), organiserId, VenueDetails("Hall", "Turin", "Europe/Rome"))
    private val seat = PlanSeat("seat", "Main", "A", "1")
    private val plan = SeatingPlan.create(PlanId("plan"), venue.venueId, 1, "Main", listOf(seat))
    private val event =
        Event.create(
            EventId("event"),
            organiserId,
            EventDetails("Film", "Description", EventPublicationState.PUBLISHED),
        )
    private val session =
        Session.createDraft(
            SessionId("session"),
            event.eventId,
            organiserId,
            SessionConfiguration(
                venueId = venue.venueId,
                planId = plan.planId,
                startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
                endsAt = null,
                salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
                salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
                priceTiers = listOf(PriceTier("standard", "Standard", Money.parseEur("12.00"))),
                seatPrices = listOf(SeatPrice(seat.seatId, "standard")),
            ),
            venue,
            plan,
        )

    @Test
    fun `idempotent result snapshots round trip every supported aggregate`() {
        assertRoundTrip(session)
        assertRoundTrip(venue)
        assertRoundTrip(event)
        assertRoundTrip(plan)
    }

    @Test
    fun `idempotent result snapshots reject unsupported values and types`() {
        assertFailsWith<IllegalArgumentException> { ResultSnapshots.toJson(mapper, "unsupported") }
        assertFailsWith<IllegalArgumentException> {
            ResultSnapshots.fromJson(mapper, "{}", String::class)
        }
    }

    @Test
    fun `legacy session snapshots default their configuration version`() {
        val snapshot =
            SessionSnapshot(
                sessionId = session.sessionId.value,
                eventId = session.eventId.value,
                organiserId = session.organiserId.value,
                venueId = session.venueId.value,
                planId = session.planId.value,
                state = session.state.name,
                startsAt = session.startsAt,
                endsAt = session.endsAt,
                timeZone = session.timeZone,
                startsLocal = session.startsLocal,
                salesOpenAt = session.salesOpenAt,
                salesCloseAt = session.salesCloseAt,
                priceTiers =
                    session.priceTiers.map {
                        SessionSnapshot.PriceTierSnapshot(
                            it.priceTierId,
                            it.name,
                            it.price.formattedAmount(),
                            it.price.currency,
                        )
                    },
                seatPrices =
                    session.seatPrices.map {
                        SessionSnapshot.SeatPriceSnapshot(it.seatId, it.priceTierId)
                    },
                version = session.version,
            )
        assertEquals(1L, snapshot.configurationVersion)
        assertEquals(session, snapshot.toDomain())
    }

    private inline fun <reified T : Any> assertRoundTrip(value: T) {
        val json = ResultSnapshots.toJson(mapper, value)
        assertEquals(value, ResultSnapshots.fromJson(mapper, json, T::class))
    }
}
