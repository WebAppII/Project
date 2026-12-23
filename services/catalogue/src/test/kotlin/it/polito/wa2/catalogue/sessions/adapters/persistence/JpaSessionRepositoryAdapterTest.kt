package it.polito.wa2.catalogue.sessions.adapters.persistence

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import jakarta.persistence.EntityManager
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import java.time.Clock
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertFailsWith

/**
 * Tests how the adapter reports a missing session when it tries to reload it after insertion.
 * The integration tests cover the adapter's behaviour on PostgreSQL (L22).
 */
class JpaSessionRepositoryAdapterTest {
    private val venue = Venue.create(VenueId("venue"), OrganiserId("organiser"), VenueDetails("Hall", "Turin", "Europe/Rome"))
    private val seat = PlanSeat(SeatId("seat"), "Main", "A", "1")
    private val plan = SeatingPlan.create(PlanId("plan"), venue.venueId, 1, "Main", listOf(seat))
    private val session =
        Session.createDraft(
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
                priceTiers = listOf(PriceTier(PriceTierId("tier"), "Standard", Money.parseEur("12.00"))),
                seatPrices = listOf(SeatPrice(seat.seatId, PriceTierId("tier"))),
            ),
            venue,
            plan,
        )

    @Test
    fun `create reports when the inserted session cannot be reloaded`() {
        // Arrange
        val repository = mock<SpringDataSessionRepository>()
        whenever(repository.findWithPriceTiersById("session")).thenReturn(null)
        val adapter =
            JpaSessionRepositoryAdapter(
                repository,
                mock(),
                mock(),
                mock<EntityManager>(),
                Clock.fixed(Instant.parse("2026-01-01T00:00:00Z"), ZoneOffset.UTC),
            )

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { adapter.create(session) }

        // Assert
        assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
    }
}
