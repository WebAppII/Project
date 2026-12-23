package it.polito.wa2.catalogue.idempotency.adapters.persistence

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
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
    private val seat = PlanSeat(SeatId("seat"), "Main", "A", "1")
    private val plan = SeatingPlan.create(PlanId("plan"), venue.venueId, 1, "Main", listOf(seat))
    private val event =
        Event(
            EventId("event"),
            organiserId,
            EventDetails("Film", "Description", EventPublicationState.PUBLISHED),
            version = 1,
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
                priceTiers = listOf(PriceTier(PriceTierId("standard"), "Standard", Money.parseEur("12.00"))),
                seatPrices = listOf(SeatPrice(seat.seatId, PriceTierId("standard"))),
            ),
            venue,
            plan,
        )

    @Test
    fun `idempotent result snapshots round trip every supported aggregate`() {
        // Arrange (inline inputs or shared fixtures)

        // Act + Assert
        assertRoundTrip(session)
        assertRoundTrip(venue)
        assertRoundTrip(event)
        assertRoundTrip(plan)
    }

    @Test
    fun `idempotent result snapshots reject unsupported values and types`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actionUnderTest: () -> Unit = { ResultSnapshots.toJson(mapper, "unsupported") }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest)

        // Act
        val actionUnderTest2: () -> Unit = {
            ResultSnapshots.fromJson(mapper, "{}", String::class)
        }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest2)
    }

    @Test
    fun `a session snapshot defaults its configuration version to 1`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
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
                            it.priceTierId.value,
                            it.name,
                            it.price.formattedAmount(),
                            it.price.currency.code,
                        )
                    },
                seatPrices =
                    session.seatPrices.map {
                        SessionSnapshot.SeatPriceSnapshot(it.seatId.value, it.priceTierId.value)
                    },
                version = session.version,
            )

        // Assert
        assertEquals(1L, snapshot.configurationVersion)
        assertEquals(session, snapshot.toDomain())
    }

    private inline fun <reified T : Any> assertRoundTrip(value: T) {
        val json = ResultSnapshots.toJson(mapper, value)
        assertEquals(value, ResultSnapshots.fromJson(mapper, json, T::class))
    }
}
