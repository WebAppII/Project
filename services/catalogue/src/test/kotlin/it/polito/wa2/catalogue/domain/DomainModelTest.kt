package it.polito.wa2.catalogue.domain

import it.polito.wa2.catalogue.domain.common.DomainValidationException
import it.polito.wa2.catalogue.domain.common.Page
import it.polito.wa2.catalogue.domain.common.ResourceConflictException
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventArchivedException
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.events.InvalidEventStateTransitionException
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlanNotFoundException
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
import it.polito.wa2.catalogue.domain.sessions.SessionPageKey
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.sessions.InvalidSessionStateTransitionException
import it.polito.wa2.catalogue.domain.sessions.SessionNotEditableException
import it.polito.wa2.catalogue.domain.sessions.SessionValidationException
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import java.math.BigDecimal
import java.time.Instant
import java.time.OffsetDateTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotSame
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.test.assertFailsWith

class DomainModelTest {
    private val venueId = VenueId("venue-1")
    private val planId = PlanId("plan-1")
    private val eventId = EventId("event-1")
    private val organiserId = OrganiserId("organiser-1")
    private val seat = PlanSeat("seat-1", "Main", "A", "1")
    private val venue = Venue.create(venueId, organiserId, VenueDetails("Hall", "Turin", "Europe/Rome"))
    private val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))

    private fun configuration(
        startsAt: OffsetDateTime = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
        endsAt: OffsetDateTime? = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
        salesOpenAt: Instant = Instant.parse("2026-01-01T10:00:00Z"),
        salesCloseAt: Instant = Instant.parse("2027-07-10T19:00:00Z"),
        tiers: List<PriceTier> = listOf(PriceTier("tier-1", "Standard", Money.parseEur("12.00"))),
        prices: List<SeatPrice> = listOf(SeatPrice("seat-1", "tier-1"))
    ) = SessionConfiguration(venueId, planId, startsAt, endsAt, salesOpenAt, salesCloseAt, tiers, prices)

    private fun draft(
        state: SessionStatus = SessionStatus.DRAFT,
        configuration: SessionConfiguration = configuration()
    ) = Session.createDraft(
        SessionId("session-1"),
        eventId,
        organiserId,
        configuration,
        venue,
        plan
    ).copy(state = state)

    @Test
    fun `event publication state machine and creation validate every state`() {
        assertTrue(EventPublicationState.DRAFT.canMoveTo(EventPublicationState.DRAFT))
        assertTrue(EventPublicationState.DRAFT.canMoveTo(EventPublicationState.PUBLISHED))
        assertTrue(EventPublicationState.DRAFT.canMoveTo(EventPublicationState.ARCHIVED))
        assertTrue(EventPublicationState.PUBLISHED.canMoveTo(EventPublicationState.ARCHIVED))
        assertFalse(EventPublicationState.PUBLISHED.canMoveTo(EventPublicationState.DRAFT))
        assertTrue(EventPublicationState.ARCHIVED.canMoveTo(EventPublicationState.ARCHIVED))
        assertFalse(EventPublicationState.ARCHIVED.canMoveTo(EventPublicationState.PUBLISHED))

        assertEquals(1, Event.create(eventId, organiserId, EventDetails("Film", "", EventPublicationState.DRAFT)).version)
        assertEquals(1, Event.create(eventId, organiserId, EventDetails("Film", "", EventPublicationState.PUBLISHED)).version)
        assertFailsWith<DomainValidationException> { EventDetails(" ", "", EventPublicationState.DRAFT) }
        assertFailsWith<DomainValidationException> {
            Event.create(eventId, organiserId, EventDetails("Film", "", EventPublicationState.ARCHIVED))
        }
        assertFailsWith<IllegalArgumentException> {
            Event(eventId, organiserId, EventDetails("Film", "", EventPublicationState.DRAFT), 0)
        }
    }

    @Test
    fun `event replacement handles no-op legal transitions and terminal states`() {
        val draft = Event.create(eventId, organiserId, EventDetails("Film", "", EventPublicationState.DRAFT))
        assertSame(draft, draft.replaceDetails(draft.details))
        assertEquals(EventPublicationState.PUBLISHED, draft.replaceDetails(
            EventDetails("Film", "", EventPublicationState.PUBLISHED)
        ).details.publicationState)
        val published = draft.replaceDetails(EventDetails("Film", "", EventPublicationState.PUBLISHED))
        assertFailsWith<InvalidEventStateTransitionException> {
            published.replaceDetails(EventDetails("Film", "", EventPublicationState.DRAFT))
        }
        val archived = published.replaceDetails(EventDetails("Film", "", EventPublicationState.ARCHIVED))
        assertSame(archived, archived.replaceDetails(archived.details))
        assertFailsWith<EventArchivedException> {
            archived.replaceDetails(EventDetails("Changed", "", EventPublicationState.ARCHIVED))
        }
    }

    @Test
    fun `venue validates details and supports immutable replacement`() {
        assertFailsWith<DomainValidationException> { VenueDetails("", "Turin", "Europe/Rome") }
        assertFailsWith<DomainValidationException> { VenueDetails("Hall", " ", "Europe/Rome") }
        assertFailsWith<DomainValidationException> { VenueDetails("Hall", "Turin", "+02:00") }
        assertFailsWith<DomainValidationException> { VenueDetails("Hall", "Turin", "No/Such_Zone") }
        assertFailsWith<IllegalArgumentException> { Venue(venueId, organiserId, venue.details, 0) }
        assertEquals(1, venue.version)
        val changed = venue.replaceDetails(VenueDetails("New Hall", "Milan", "Europe/Rome"))
        assertEquals("New Hall", changed.details.name)
        assertEquals(venueId, changed.venueId)
        assertEquals(1, changed.version)
        assertEquals("Europe/Rome", changed.zoneId.id)
    }

    @Test
    fun `seating plans require a name seats and unique identifiers and labels`() {
        assertFailsWith<DomainValidationException> { SeatingPlan.create(planId, venueId, 1, " ", listOf(seat)) }
        assertFailsWith<DomainValidationException> { SeatingPlan.create(planId, venueId, 1, "Main", emptyList()) }
        assertFailsWith<DomainValidationException> {
            SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat, seat.copy(number = "2")))
        }
        assertFailsWith<DomainValidationException> {
            SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat, seat.copy(seatId = "seat-2")))
        }
        assertFailsWith<IllegalArgumentException> { SeatingPlan(planId, venueId, 0, "Main", listOf(seat)) }
        assertEquals(1, plan.version)
        assertEquals(listOf(seat), plan.seats)
    }

    @Test
    fun `money parsing enforces euro and exact decimal precision`() {
        val twelveEuros = Money.parseEur("12.00")
        assertEquals(BigDecimal("12.00"), twelveEuros.amount)
        assertEquals("12.00", twelveEuros.formattedAmount())
        assertEquals("0.50", Money.parseEur("0.50").formattedAmount())
        listOf("", "01.00", "1.0", "1.000", "-1.00", "1,00", "1.00x").forEach {
            assertFailsWith<DomainValidationException> { Money.parseEur(it) }
        }
        assertFailsWith<DomainValidationException> { Money(BigDecimal("-0.01")) }
        assertFailsWith<DomainValidationException> { Money(BigDecimal("1.00"), "USD") }
        assertFailsWith<ArithmeticException> { Money(BigDecimal("1.001")).formattedAmount() }
        assertFailsWith<DomainValidationException> { PriceTier("", "Standard", Money.parseEur("1.00")) }
        assertFailsWith<DomainValidationException> { PriceTier("tier", " ", Money.parseEur("1.00")) }
        assertFailsWith<DomainValidationException> { SeatPrice("", "tier") }
        assertFailsWith<DomainValidationException> { SeatPrice("seat", "") }
    }

    @Test
    fun `session identifiers and seat fields reject blanks`() {
        assertFailsWith<IllegalArgumentException> { SessionId(" ") }
        assertFailsWith<IllegalArgumentException> { EventId("") }
        assertFailsWith<IllegalArgumentException> { OrganiserId("") }
        assertFailsWith<IllegalArgumentException> { VenueId("") }
        assertFailsWith<IllegalArgumentException> { PlanId("") }
        assertFailsWith<DomainValidationException> { PlanSeat("", "Main", "A", "1") }
        assertFailsWith<DomainValidationException> { PlanSeat("s", " ", "A", "1") }
        assertFailsWith<DomainValidationException> { PlanSeat("s", "Main", "", "1") }
        assertFailsWith<DomainValidationException> { PlanSeat("s", "Main", "A", "") }
    }

    @Test
    fun `session configuration validates matching references schedule sales and price assignments`() {
        configuration().validateAgainst(venue, plan)

        val invalid = listOf<SessionConfiguration.() -> SessionConfiguration>(
            { copy(venueId = VenueId("other")) },
            { copy(planId = PlanId("other")) },
            { copy(endsAt = startsAt.minusMinutes(1)) },
            { copy(salesOpenAt = salesCloseAt) },
            { copy(salesCloseAt = startsAt.toInstant().plusSeconds(1)) },
            { copy(priceTiers = emptyList()) },
            { copy(priceTiers = priceTiers + priceTiers) },
            { copy(seatPrices = emptyList()) },
            { copy(seatPrices = seatPrices + seatPrices) },
            { copy(seatPrices = listOf(SeatPrice("seat-1", "unknown"))) },
            { copy(seatPrices = listOf(SeatPrice("other", "tier-1"))) }
        )
        invalid.forEach { change ->
            assertFailsWith<DomainValidationException> { change(configuration()).validateAgainst(venue, plan) }
        }

        assertFailsWith<DomainValidationException> {
            configuration(prices = listOf(SeatPrice("seat-1", "tier-1"))).validateAgainst(
                venue,
                SeatingPlan.create(
                    planId, venueId, 1, "Main",
                    listOf(seat, PlanSeat("seat-2", "Main", "A", "2"))
                )
            )
        }
        val otherPlanVenue = Venue.create(VenueId("other-venue"), organiserId, venue.details)
        val foreignPlan = SeatingPlan.create(PlanId("foreign-plan"), otherPlanVenue.venueId, 1, "Foreign", listOf(seat))
        assertFailsWith<DomainValidationException> {
            configuration().copy(planId = foreignPlan.planId).validateAgainst(venue, foreignPlan)
        }

        val offsetMismatch = configuration(startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+01:00"))
        assertFailsWith<DomainValidationException> { offsetMismatch.validateAgainst(venue, plan) }
        assertFailsWith<DomainValidationException> {
            configuration().validateAgainst(venue, plan.copy(venueId = VenueId("other")))
        }
        assertFailsWith<SessionValidationException> { throw SessionValidationException("validation") }
    }

    @Test
    fun `session creation configuration normalization and versioning are deterministic`() {
        val created = Session.createDraft(
            SessionId("session-1"), eventId, organiserId, configuration(), venue, plan
        )
        assertEquals(SessionStatus.DRAFT, created.state)
        assertEquals(1, created.version)
        assertEquals(1, created.configurationVersion)
        assertEquals("2027-07-10T21:00:00", created.startsLocal)
        assertEquals(venue.details.timeZone, created.timeZone)
        assertEquals(
            null,
            Session.createDraft(
                SessionId("session-no-end"),
                eventId,
                organiserId,
                configuration(endsAt = null),
                venue,
                plan
            ).endsAt
        )

        val reordered = configuration(
            tiers = listOf(PriceTier("z", "Z", Money.parseEur("2.00")), PriceTier("a", "A", Money.parseEur("1.00"))),
            prices = listOf(SeatPrice("seat-2", "z"), SeatPrice("seat-1", "a"))
        )
        val largerPlan = SeatingPlan.create(
            PlanId("plan-1"), venueId, 1, "Main",
            listOf(seat, PlanSeat("seat-2", "Main", "A", "2"))
        )
        val matchingConfig = reordered.copy(
            priceTiers = reordered.priceTiers,
            seatPrices = reordered.seatPrices
        )
        val session = Session.createDraft(
            SessionId("session-2"), eventId, organiserId, matchingConfig, venue, largerPlan
        )
        assertEquals(listOf("a", "z"), session.priceTiers.map { it.priceTierId })
        assertEquals(listOf("seat-1", "seat-2"), session.seatPrices.map { it.seatId })

        val noChange = created.reconfigure(configuration(), venue, plan)
        assertEquals(created, noChange)
        val changed = created.reconfigure(
            configuration(salesCloseAt = Instant.parse("2027-07-10T18:00:00Z")), venue, plan
        )
        assertEquals(2, changed.configurationVersion)
        assertEquals(created.version, changed.version)
        assertEquals(Instant.parse("2027-07-10T19:00:00Z"), created.salesCloseAt)
        assertNotSame(created, changed)
        assertEquals(
            null,
            created.reconfigure(configuration(endsAt = null), venue, plan).endsAt
        )
        assertFailsWith<IllegalArgumentException> { created.copy(configurationVersion = 0) }
        assertFailsWith<IllegalArgumentException> { created.copy(version = 0) }
    }

    @Test
    fun `session state transitions enforce provisioning lifecycle`() {
        val draft = draft()
        val provisioning = draft.startProvisioning()
        assertEquals(SessionStatus.PROVISIONING, provisioning.state)
        assertEquals(SessionStatus.READY, provisioning.markReady().state)
        assertEquals(SessionStatus.FAILED, provisioning.markProvisioningFailed().state)
        assertEquals(SessionStatus.PROVISIONING, draft.copy(state = SessionStatus.FAILED).startProvisioning().state)
        listOf(SessionStatus.PROVISIONING, SessionStatus.READY, SessionStatus.CANCELLED).forEach { state ->
            assertFailsWith<InvalidSessionStateTransitionException> { draft.copy(state = state).startProvisioning() }
        }
        assertFailsWith<InvalidSessionStateTransitionException> { draft.markReady() }
        assertFailsWith<InvalidSessionStateTransitionException> { draft.markProvisioningFailed() }
        listOf(SessionStatus.DRAFT, SessionStatus.READY, SessionStatus.FAILED, SessionStatus.CANCELLED).forEach { state ->
            assertFailsWith<InvalidSessionStateTransitionException> { draft.copy(state = state).markReady() }
            assertFailsWith<InvalidSessionStateTransitionException> { draft.copy(state = state).markProvisioningFailed() }
        }
        assertFailsWith<SessionNotEditableException> {
            draft.copy(state = SessionStatus.READY).reconfigure(configuration(), venue, plan)
        }
    }

    @Test
    fun `pages retain lookahead key only when more rows exist`() {
        assertEquals(
            Page<String, String>(emptyList(), null),
            Page.fromLookahead<String, String>(emptyList(), 2) { it }
        )
        assertEquals(
            Page<String, String>(listOf("one", "two"), null),
            Page.fromLookahead<String, String>(listOf("one", "two"), 2) { it }
        )
        assertEquals(
            Page<String, String>(listOf("one", "two"), "two"),
            Page.fromLookahead<String, String>(listOf("one", "two", "three"), 2) { it }
        )
        val key = SessionPageKey(Instant.EPOCH, SessionId("session"))
        assertEquals(Instant.EPOCH, key.startsAt)
        assertEquals("session", key.sessionId.value)
    }

    @Test
    fun `domain exceptions expose expected resource information`() {
        val notFound = it.polito.wa2.catalogue.domain.venues.VenueNotFoundException(venueId)
        assertEquals("Venue", notFound.resource)
        assertTrue(notFound.message!!.contains(venueId.value))
        val missingPlan = SeatingPlanNotFoundException(planId)
        assertEquals("Seating plan", missingPlan.resource)
        assertTrue(missingPlan.message!!.contains(planId.value))
        val conflict = ResourceConflictException("conflict")
        assertEquals("conflict", conflict.message)
    }
}
