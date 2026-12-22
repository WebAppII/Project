package it.polito.wa2.catalogue.sessions.domain

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.common.domain.configuration
import it.polito.wa2.catalogue.common.domain.draftSession
import it.polito.wa2.catalogue.common.domain.eventId
import it.polito.wa2.catalogue.common.domain.organiserId
import it.polito.wa2.catalogue.common.domain.plan
import it.polito.wa2.catalogue.common.domain.planId
import it.polito.wa2.catalogue.common.domain.seat
import it.polito.wa2.catalogue.common.domain.venue
import it.polito.wa2.catalogue.common.domain.venueId
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.venues.domain.Venue
import java.time.Instant
import java.time.OffsetDateTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import org.junit.jupiter.api.Named.named
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.Arguments
import org.junit.jupiter.params.provider.Arguments.arguments
import org.junit.jupiter.params.provider.MethodSource
import org.junit.jupiter.params.provider.ValueSource

/** A session: its configuration rules, its creation and reconfiguration, and the provisioning lifecycle (L15). */
class SessionTest {

    @Test
    fun `an unknown session status is rejected`() {
        val error = assertFailsWith<IllegalArgumentException> {
            SessionStatus.fromName("UNKNOWN")
        }

        assertEquals("Unknown session status 'UNKNOWN'", error.message)
    }
    private val twoSeatPlan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat, PlanSeat(SeatId("seat-2"), "Main", "A", "2")))
    private val draft = draftSession()

    // ---------------------------------------------------------------- configuration

    @Test
    fun `a complete configuration is valid for its venue and plan`() {
        configuration().validateAgainst(venue, plan)
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("invalidChanges")
    fun `an inconsistent configuration is refused`(change: SessionConfiguration.() -> SessionConfiguration) {
        assertFailsWith<DomainValidationException> { configuration().change().validateAgainst(venue, plan) }
    }

    @Test
    fun `a start whose offset differs from the venue time zone is refused`() {
        val wrongOffset = configuration(startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+01:00"))

        assertFailsWith<DomainValidationException> { wrongOffset.validateAgainst(venue, plan) }
    }

    @Test
    fun `every seat of the plan needs a price`() {
        assertFailsWith<DomainValidationException> { configuration().validateAgainst(venue, twoSeatPlan) }
    }

    @Test
    fun `a plan of another venue is refused`() {
        assertFailsWith<DomainValidationException> {
            configuration().validateAgainst(venue, plan.copy(venueId = VenueId("other")))
        }
    }

    @Test
    fun `a configuration naming a plan of another venue is refused`() {
        val otherVenue = Venue.create(VenueId("other-venue"), organiserId, venue.details)
        val foreignPlan = SeatingPlan.create(PlanId("foreign-plan"), otherVenue.venueId, 1, "Foreign", listOf(seat))

        assertFailsWith<DomainValidationException> {
            configuration().copy(planId = foreignPlan.planId).validateAgainst(venue, foreignPlan)
        }
    }

    // ---------------------------------------------------------------- creation and reconfiguration

    @Test
    fun `a new session is a draft at version 1 with its local start time`() {
        assertEquals(SessionStatus.DRAFT, draft.state)
        assertEquals(1, draft.version)
        assertEquals(1, draft.configurationVersion)
        assertEquals("2027-07-10T21:00:00", draft.startsLocal)
        assertEquals("Europe/Rome", draft.timeZone)
    }

    @Test
    fun `a session may have no end time`() {
        assertNull(draftSession(configuration(endsAt = null)).endsAt)
    }

    @Test
    fun `pricing is stored in identifier order whatever the order of the request`() {
        val unordered =
            configuration(
                tiers = listOf(PriceTier(PriceTierId("z"), "Z", Money.parseEur("2.00")), PriceTier(PriceTierId("a"), "A", Money.parseEur("1.00"))),
                prices = listOf(SeatPrice(SeatId("seat-2"), PriceTierId("z")), SeatPrice(SeatId("seat-1"), PriceTierId("a"))),
            )

        val session = Session.createDraft(SessionId("session-2"), eventId, organiserId, unordered, venue, twoSeatPlan)

        assertEquals(listOf("a", "z"), session.priceTiers.map { it.priceTierId.value })
        assertEquals(listOf("seat-1", "seat-2"), session.seatPrices.map { it.seatId.value })
    }

    @Test
    fun `reconfiguring with the same configuration changes nothing`() {
        assertEquals(draft, draft.reconfigure(configuration(), venue, plan))
    }

    @Test
    fun `a new configuration advances the configuration version only`() {
        val changed = draft.reconfigure(configuration(salesCloseAt = Instant.parse("2027-07-10T18:00:00Z")), venue, plan)

        assertEquals(Instant.parse("2027-07-10T18:00:00Z"), changed.salesCloseAt)
        assertEquals(2, changed.configurationVersion)
        assertEquals(draft.version, changed.version)
    }

    @Test
    fun `reconfiguring without an end time removes it`() {
        assertNull(draft.reconfigure(configuration(endsAt = null), venue, plan).endsAt)
    }

    @Test
    fun `a session that left the draft state cannot be reconfigured`() {
        assertFailsWith<SessionNotEditableException> {
            draft.restoredWith(state = SessionStatus.READY).reconfigure(configuration(), venue, plan)
        }
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("versionsBelowOne")
    fun `session versions are at least 1`(invalid: Session.() -> Session) {
        assertFailsWith<IllegalArgumentException> { draft.invalid() }
    }

    // ---------------------------------------------------------------- provisioning lifecycle

    @ParameterizedTest(name = "from {0}")
    @ValueSource(strings = ["DRAFT", "FAILED"])
    fun `provisioning starts from a draft or after a failure`(fromName: String) {
        val from = SessionStatus.fromName(fromName)
        assertEquals(SessionStatus.PROVISIONING, draft.restoredWith(state = from).startProvisioning().state)
    }

    @ParameterizedTest(name = "from {0}")
    @ValueSource(strings = ["PROVISIONING", "READY"])
    fun `provisioning cannot start from any other state`(fromName: String) {
        val from = SessionStatus.fromName(fromName)
        assertFailsWith<InvalidSessionStateTransitionException> { draft.restoredWith(state = from).startProvisioning() }
    }

    @Test
    fun `a provisioning session becomes ready or failed`() {
        val provisioning = draft.startProvisioning()

        assertEquals(SessionStatus.READY, provisioning.markReady().state)
        assertEquals(SessionStatus.FAILED, provisioning.markProvisioningFailed().state)
    }

    @ParameterizedTest(name = "from {0}")
    @ValueSource(strings = ["DRAFT", "READY", "FAILED"])
    fun `only a provisioning session becomes ready or failed`(fromName: String) {
        val from = SessionStatus.fromName(fromName)
        assertFailsWith<InvalidSessionStateTransitionException> { draft.restoredWith(state = from).markReady() }
        assertFailsWith<InvalidSessionStateTransitionException> { draft.restoredWith(state = from).markProvisioningFailed() }
    }

    companion object {
        @JvmStatic
        fun invalidChanges(): List<Arguments> =
            listOf<Pair<String, SessionConfiguration.() -> SessionConfiguration>>(
                "another venue" to { copy(venueId = VenueId("other")) },
                "another plan" to { copy(planId = PlanId("other")) },
                "an end before the start" to { copy(endsAt = startsAt.minusMinutes(1)) },
                "an empty sales window" to { copy(salesOpenAt = salesCloseAt) },
                "sales closing after the start" to { copy(salesCloseAt = startsAt.toInstant().plusSeconds(1)) },
                "no price tiers" to { copy(priceTiers = emptyList()) },
                "a duplicated price tier" to { copy(priceTiers = priceTiers + priceTiers) },
                "no seat prices" to { copy(seatPrices = emptyList()) },
                "a seat priced twice" to { copy(seatPrices = seatPrices + seatPrices) },
                "an unknown price tier" to { copy(seatPrices = listOf(SeatPrice(SeatId("seat-1"), PriceTierId("unknown")))) },
                "a seat outside the plan" to { copy(seatPrices = listOf(SeatPrice(SeatId("other"), PriceTierId("tier-1")))) },
            ).map { (case, change) -> arguments(named(case, change)) }

        @JvmStatic
        fun versionsBelowOne(): List<Arguments> =
            listOf<Pair<String, Session.() -> Session>>(
                "configuration version 0" to { restoredWith(configurationVersion = 0) },
                "version 0" to { restoredWith(version = 0) },
            ).map { (case, change) -> arguments(named(case, change)) }

        /** Every session state with every event state, a missing event included. */
        @JvmStatic
        fun visibilityCases(): List<Arguments> =
            listOf("DRAFT", "PROVISIONING", "READY", "FAILED").flatMap { sessionState ->
                (EventPublicationState.entries + listOf(null)).map { eventState -> arguments(sessionState, eventState) }
            }
    }

    @ParameterizedTest(name = "session {0}, event {1}")
    @MethodSource("visibilityCases")
    fun `a session is public only when ready and its event is published`(
        sessionState: String,
        eventState: EventPublicationState?,
    ) {
        // Only one of the 16 combinations is public
        val expected = sessionState == "READY" && eventState == EventPublicationState.PUBLISHED

        assertEquals(expected, draft.restoredWith(state = SessionStatus.fromName(sessionState)).isPublic(eventState))
    }
}
