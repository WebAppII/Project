package it.polito.wa2.catalogue.adapters.outbound.persistence

import it.polito.wa2.catalogue.adapters.outbound.persistence.events.EventEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.idempotency.IdempotencyRecordEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.idempotency.IdempotencyRecordId
import it.polito.wa2.catalogue.adapters.outbound.persistence.outbox.SessionProvisioningOutboxEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.seatingplans.PlanSeatEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.seatingplans.SeatingPlanEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.sessions.SessionEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.sessions.SessionPriceTierEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.sessions.SessionSeatPriceEntity
import it.polito.wa2.catalogue.adapters.outbound.persistence.venues.VenueEntity
import it.polito.wa2.catalogue.application.ports.outbound.OutboxStatus
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse

class PersistenceEntitiesTest {
    private val now = Instant.parse("2026-01-01T00:00:00Z")

    @Test
    fun `event and venue entity identity and properties are stable`() {
        val event = EventEntity("event", "organiser", "title", "description", EventPublicationState.PUBLISHED, 2)
        assertEquals("event", event.eventId)
        assertEquals("organiser", event.organiserId)
        assertEquals("title", event.title)
        assertEquals("description", event.description)
        assertEquals(EventPublicationState.PUBLISHED, event.publicationState)
        assertEquals(2L, event.version)
        assertEquals(event, event)
        assertEquals(event, EventEntity("event", "other", "other", "other", EventPublicationState.DRAFT))
        assertFalse(event.equals("event"))
        assertEquals(event.hashCode(), EventEntity("event", "", "", "", EventPublicationState.DRAFT).hashCode())
        assertEquals(1L, EventEntity("default-version", "organiser", "title", "", EventPublicationState.DRAFT).version)

        val venue = VenueEntity("venue", "organiser", "Hall", "Turin", "Europe/Rome", 3)
        assertEquals(listOf("venue", "organiser", "Hall", "Turin", "Europe/Rome", 3L), listOf(
            venue.venueId, venue.organiserId, venue.name, venue.address, venue.timeZone, venue.version
        ))
        assertEquals(venue, venue)
        assertEquals(venue, VenueEntity("venue", "other", "", "", "", 1))
        assertFalse(venue.equals("venue"))
        assertEquals(venue.hashCode(), VenueEntity("venue", "", "", "", "").hashCode())
        assertEquals(1L, VenueEntity("default-version", "organiser", "Hall", "Turin", "Europe/Rome").version)
    }

    @Test
    fun `seating plan and seat entity keys implement value identity`() {
        val plan = SeatingPlanEntity("plan", "venue", 2, "Main")
        assertEquals(listOf("plan", "venue", 2L, "Main"), listOf(plan.planId, plan.venueId, plan.version, plan.name))
        assertEquals(plan, plan)
        assertEquals(plan, SeatingPlanEntity("plan", "other", 9, "other"))
        assertFalse(plan.equals("plan"))
        assertEquals(plan.hashCode(), SeatingPlanEntity("plan", "", 0, "").hashCode())

        val seat = PlanSeatEntity("plan", "seat", "Main", "A", "1")
        assertEquals("seat", seat.toDomain().seatId)
        assertEquals(seat, seat)
        assertEquals(seat, PlanSeatEntity("plan", "seat", "Other", "B", "2"))
        assertFalse(seat.equals("seat"))
        assertFalse(seat == PlanSeatEntity("other", "seat", "Main", "A", "1"))
        assertEquals(seat.hashCode(), PlanSeatEntity("plan", "seat", "", "", "").hashCode())
    }

    @Test
    fun `session and pricing entities expose persistence fields and use composite identity`() {
        assertEquals(1L, SessionEntity(
            "default-version", "event", "organiser", "venue", "plan", SessionStatus.DRAFT,
            now, null, "Europe/Rome", "2026-01-01T01:00", now, now, createdAt = now, updatedAt = now
        ).version)
        val session = SessionEntity(
            sessionId = "session",
            eventId = "event",
            organiserId = "organiser",
            venueId = "venue",
            planId = "plan",
            state = SessionStatus.DRAFT,
            startsAt = now,
            endsAt = null,
            timeZone = "Europe/Rome",
            startsLocal = "2026-01-01T01:00",
            salesOpenAt = now,
            salesCloseAt = now.plusSeconds(60),
            configurationVersion = 2,
            version = 3,
            createdAt = now,
            updatedAt = now
        )
        assertEquals(
            listOf(
                "session", "event", "organiser", "venue", "plan", SessionStatus.DRAFT,
                now, null, "Europe/Rome", "2026-01-01T01:00", now, now.plusSeconds(60),
                2L, 3L, now, now
            ),
            listOf(
                session.sessionId, session.eventId, session.organiserId, session.venueId, session.planId,
                session.state, session.startsAt, session.endsAt, session.timeZone, session.startsLocal,
                session.salesOpenAt, session.salesCloseAt, session.configurationVersion, session.version,
                session.createdAt, session.updatedAt
            )
        )
        assertEquals(session, session)
        assertEquals(session, SessionEntity(
            "session", "other", "other", "other", "other", SessionStatus.READY,
            now, now, "", "", now, now, createdAt = now, updatedAt = now
        ))
        assertFalse(session.equals("session"))
        assertEquals(session.hashCode(), SessionEntity(
            "session", "", "", "", "", SessionStatus.DRAFT, now, null, "", "", now, now,
            createdAt = now, updatedAt = now
        ).hashCode())

        val tier = SessionPriceTierEntity("session", "tier", "Standard", "12.00", "EUR", session)
        assertEquals("Standard", tier.toDomain().name)
        assertEquals(tier, tier)
        assertEquals(tier, SessionPriceTierEntity("session", "tier", "", "", ""))
        assertFalse(tier.equals("tier"))
        assertFalse(tier == SessionPriceTierEntity("session", "other", "", "", ""))
        assertEquals(tier.hashCode(), SessionPriceTierEntity("session", "tier", "", "", "").hashCode())

        val seatPrice = SessionSeatPriceEntity("session", "seat", "plan", "tier", session)
        assertEquals("plan", seatPrice.planId)
        assertEquals("tier", seatPrice.toDomain().priceTierId)
        assertEquals(seatPrice, seatPrice)
        assertEquals(seatPrice, SessionSeatPriceEntity("session", "seat", "", "", null))
        assertFalse(seatPrice.equals("seat"))
        assertFalse(seatPrice == SessionSeatPriceEntity("session", "other", "", "", null))
        assertEquals(
            seatPrice.hashCode(),
            SessionSeatPriceEntity("session", "seat", "", "", null).hashCode()
        )
    }

    @Test
    fun `idempotency and outbox entities expose all fields`() {
        val emptyKey = IdempotencyRecordId()
        assertEquals(listOf("", "", ""), listOf(emptyKey.callerId, emptyKey.endpoint, emptyKey.idempotencyKey))
        val key = IdempotencyRecordId("caller", "operation", "key")
        val record = IdempotencyRecordEntity(key, "hash", "{}", now)
        assertEquals(listOf("caller", "operation", "key"), listOf(key.callerId, key.endpoint, key.idempotencyKey))
        assertEquals(listOf(key, "hash", "{}", now), listOf(record.id, record.requestHash, record.responseBody, record.createdAt))

        val outbox = SessionProvisioningOutboxEntity(
            "outbox", "session", OutboxStatus.FAILED, 3, now, "failure", now, now
        )
        assertEquals(
            listOf("outbox", "session", OutboxStatus.FAILED, 3, now, "failure", now, now),
            listOf(
                outbox.outboxId, outbox.sessionId, outbox.status, outbox.attemptCount,
                outbox.nextAttemptAt, outbox.lastError, outbox.createdAt, outbox.updatedAt
            )
        )

        IdempotencyRecordEntity::class.java.getDeclaredConstructor().apply {
            isAccessible = true
        }.newInstance()
    }
}
