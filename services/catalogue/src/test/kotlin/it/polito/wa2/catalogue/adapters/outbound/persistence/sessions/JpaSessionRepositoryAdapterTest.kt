package it.polito.wa2.catalogue.adapters.outbound.persistence.sessions

import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.sessions.Money
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.PriceTier
import it.polito.wa2.catalogue.domain.sessions.SeatPrice
import it.polito.wa2.catalogue.domain.sessions.Session
import it.polito.wa2.catalogue.domain.sessions.SessionConfiguration
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.SessionNotFoundException
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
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
import org.mockito.kotlin.any
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import org.springframework.orm.ObjectOptimisticLockingFailureException

class JpaSessionRepositoryAdapterTest {
    private val now = Instant.parse("2026-01-01T00:00:00Z")
    private val venue = Venue.create(
        VenueId("venue"),
        OrganiserId("organiser"),
        VenueDetails("Hall", "Turin", "Europe/Rome")
    )
    private val seat = PlanSeat("seat", "Main", "A", "1")
    private val plan = it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan.create(
        PlanId("plan"),
        venue.venueId,
        1,
        "Main",
        listOf(seat)
    )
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
    fun `save converts an optimistic locking race to a conflict`() {
        val repository = mock<SpringDataSessionRepository>()
        val entity = entity(session)
        whenever(repository.findWithPriceTiersById("session")).thenReturn(entity)
        whenever(repository.findWithSeatPricesById("session")).thenReturn(entity)
        whenever(repository.saveAndFlush(any<SessionEntity>()))
            .thenThrow(mock<ObjectOptimisticLockingFailureException>())
        val adapter = JpaSessionRepositoryAdapter(
            repository,
            mock(),
            mock(),
            mock<EntityManager>(),
            Clock.fixed(now, ZoneOffset.UTC)
        )

        assertFailsWith<ConcurrentModificationException> { adapter.save(session) }
    }

    @Test
    fun `create reports when the inserted session cannot be reloaded`() {
        val repository = mock<SpringDataSessionRepository>()
        whenever(repository.findWithPriceTiersById("session")).thenReturn(null)
        val adapter = JpaSessionRepositoryAdapter(
            repository,
            mock(),
            mock(),
            mock<EntityManager>(),
            Clock.fixed(now, ZoneOffset.UTC)
        )

        assertFailsWith<SessionNotFoundException> { adapter.create(session) }
    }

    private fun entity(session: Session): SessionEntity {
        val entity = SessionEntity(
            sessionId = session.sessionId.value,
            eventId = session.eventId.value,
            organiserId = session.organiserId.value,
            venueId = session.venueId.value,
            planId = session.planId.value,
            state = session.state,
            startsAt = session.startsAt,
            endsAt = session.endsAt,
            timeZone = session.timeZone,
            startsLocal = session.startsLocal,
            salesOpenAt = session.salesOpenAt,
            salesCloseAt = session.salesCloseAt,
            configurationVersion = session.configurationVersion,
            version = session.version,
            createdAt = now,
            updatedAt = now
        )
        entity.priceTiers += SessionPriceTierEntity(
            session.sessionId.value,
            "tier",
            "Standard",
            "12.00",
            "EUR",
            entity
        )
        entity.seatPrices += SessionSeatPriceEntity(
            session.sessionId.value,
            "seat",
            "plan",
            "tier",
            entity
        )
        return entity
    }
}
