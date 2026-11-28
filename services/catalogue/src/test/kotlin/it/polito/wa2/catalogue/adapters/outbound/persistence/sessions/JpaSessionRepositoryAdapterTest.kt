package it.polito.wa2.catalogue.adapters.outbound.persistence.sessions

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
import it.polito.wa2.catalogue.domain.sessions.SessionNotFoundException
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import jakarta.persistence.EntityManager
import java.time.Clock
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertFailsWith
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever

/**
 * The behaviour of the adapter on PostgreSQL is tested in the `integration` package. This class keeps
 * only what a real database cannot be made to do: a row that vanishes right after its own insert.
 */
class JpaSessionRepositoryAdapterTest {
    private val venue = Venue.create(VenueId("venue"), OrganiserId("organiser"), VenueDetails("Hall", "Turin", "Europe/Rome"))
    private val seat = PlanSeat("seat", "Main", "A", "1")
    private val plan = SeatingPlan.create(PlanId("plan"), venue.venueId, 1, "Main", listOf(seat))
    private val session = Session.createDraft(
        SessionId("session"),
        EventId("event"),
        OrganiserId("organiser"),
        SessionConfiguration(
            venueId = venue.venueId,
            planId = plan.planId,
            startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
            endsAt = null,
            salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
            salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
            priceTiers = listOf(PriceTier("tier", "Standard", Money.parseEur("12.00"))),
            seatPrices = listOf(SeatPrice(seat.seatId, "tier"))
        ),
        venue,
        plan
    )

    @Test
    fun `create reports when the inserted session cannot be reloaded`() {
        val repository = mock<SpringDataSessionRepository>()
        whenever(repository.findWithPriceTiersById("session")).thenReturn(null)
        val adapter = JpaSessionRepositoryAdapter(
            repository,
            mock(),
            mock(),
            mock<EntityManager>(),
            Clock.fixed(Instant.parse("2026-01-01T00:00:00Z"), ZoneOffset.UTC)
        )

        assertFailsWith<SessionNotFoundException> { adapter.create(session) }
    }
}
