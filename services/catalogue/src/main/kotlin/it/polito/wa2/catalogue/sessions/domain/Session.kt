package it.polito.wa2.catalogue.sessions.domain

import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.common.domain.validate
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.venues.domain.Venue
import java.math.BigDecimal
import java.math.RoundingMode
import java.time.Instant
import java.time.OffsetDateTime
import java.time.format.DateTimeFormatter

/** Strongly-typed identifier for a session. */
@JvmInline
value class SessionId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "sessionId must not be blank" }
    }
}

/**
 * Lifecycle state of a scheduled event session (L05):
 *
 * ```
 * DRAFT ──> PROVISIONING ──> READY
 *              │    ▲
 *              ▼    │
 *             FAILED
 * ```
 *
 * A [Session] changes state only through its transition methods; there is no way to set a state directly.
 */
sealed class SessionStatus(
    val name: String,
) {
    object DRAFT : SessionStatus("DRAFT")

    object PROVISIONING : SessionStatus("PROVISIONING")

    object READY : SessionStatus("READY")

    object FAILED : SessionStatus("FAILED")

    override fun toString(): String = name

    companion object {
        fun fromName(name: String): SessionStatus =
            when (name) {
                "DRAFT" -> DRAFT
                "PROVISIONING" -> PROVISIONING
                "READY" -> READY
                "FAILED" -> FAILED
                else -> throw IllegalArgumentException("Unknown session status '$name'")
            }
    }
}

/** ISO 4217 code of the currency of a price: the catalogue sells in EUR only. */
@JvmInline
value class Currency(
    val code: String,
) {
    init {
        validate(code in SUPPORTED) { "Unsupported currency: $code" }
    }

    companion object {
        private val SUPPORTED = setOf("EUR")

        val EUR = Currency("EUR")
    }
}

/** Strongly-typed identifier for a price tier, unique within its session. */
@JvmInline
value class PriceTierId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "priceTierId must not be blank" }
    }
}

/**
 * Non-negative monetary value in EUR. [parseEur] requires exactly two fractional digits.
 */
data class Money(
    val amount: BigDecimal,
    val currency: Currency = Currency.EUR,
) {
    init {
        validate(amount >= BigDecimal.ZERO) { "Money amount must be non-negative" }
    }

    /** Returns the amount formatted as a plain decimal string with two fractional digits. */
    fun formattedAmount(): String = amount.setScale(2, RoundingMode.UNNECESSARY).toPlainString()

    companion object {
        /** Parses a decimal string matching `^(0|[1-9][0-9]*)\.[0-9]{2}$` into a [Money] instance. */
        fun parseEur(
            rawAmount: String,
            currency: Currency = Currency.EUR,
        ): Money {
            val regex = Regex("^(0|[1-9][0-9]*)\\.[0-9]{2}$")
            validate(regex.matches(rawAmount)) { "Invalid monetary amount format: $rawAmount" }
            return Money(BigDecimal(rawAmount), currency)
        }
    }
}

/** Named price tier within a session. */
data class PriceTier(
    val priceTierId: PriceTierId,
    val name: String,
    val price: Money,
) {
    init {
        validate(name.isNotBlank()) { "Price tier name must not be blank" }
    }
}

/** Assignment of a physical seat to a price tier for a session. */
data class SeatPrice(
    val seatId: SeatId,
    val priceTierId: PriceTierId,
)

/**
 * Editable configuration of a draft session, as supplied by the organiser.
 * [startsAt] keeps the offset sent by the client, which must match the venue time zone.
 */
data class SessionConfiguration(
    val venueId: VenueId,
    val planId: PlanId,
    val startsAt: OffsetDateTime,
    val endsAt: OffsetDateTime?,
    val salesOpenAt: Instant,
    val salesCloseAt: Instant,
    val priceTiers: List<PriceTier>,
    val seatPrices: List<SeatPrice>,
) {
    /**
     * Checks the configuration against the selected [venue] and [plan]: the plan belongs to the venue,
     * the schedule and sales window are consistent, and every seat of the plan has exactly one existing tier.
     * Throws `DomainValidationException` (HTTP 422) on the first violation.
     */
    fun validateAgainst(
        venue: Venue,
        plan: SeatingPlan,
    ) {
        validate(venue.venueId == venueId) { "Venue '${venue.venueId.value}' does not match '${venueId.value}'" }
        validate(plan.planId == planId) { "Seating plan '${plan.planId.value}' does not match '${planId.value}'" }
        validate(plan.venueId == venueId) {
            "Seating plan '${planId.value}' does not belong to venue '${venueId.value}'"
        }

        val expectedOffset = venue.zoneId.rules.getOffset(startsAt.toInstant())
        validate(startsAt.offset == expectedOffset) {
            "startsAt offset ${startsAt.offset} does not match time zone ${venue.details.timeZone} " +
                "($expectedOffset) at the session start"
        }
        validate(endsAt == null || endsAt.toInstant().isAfter(startsAt.toInstant())) {
            "endsAt must be later than startsAt"
        }
        validate(salesOpenAt.isBefore(salesCloseAt)) { "salesOpenAt must be earlier than salesCloseAt" }
        validate(!salesCloseAt.isAfter(startsAt.toInstant())) { "salesCloseAt must not be later than startsAt" }

        validate(priceTiers.isNotEmpty()) { "At least one price tier is required" }
        firstDuplicate(priceTiers.map { it.priceTierId.value })?.let { duplicate ->
            validate(false) { "Price tier id '$duplicate' appears more than once" }
        }
        validate(seatPrices.isNotEmpty()) { "At least one seat price assignment is required" }
        firstDuplicate(seatPrices.map { it.seatId.value })?.let { duplicate ->
            validate(false) { "Seat '$duplicate' is assigned more than once" }
        }

        val tierIds = priceTiers.map { it.priceTierId }.toSet()
        seatPrices.firstOrNull { it.priceTierId !in tierIds }?.let { assignment ->
            validate(false) {
                "Seat '${assignment.seatId.value}' references unknown price tier '${assignment.priceTierId.value}'"
            }
        }

        val planSeatIds = plan.seats.map { it.seatId }.toSet()
        val assignedSeatIds = seatPrices.map { it.seatId }.toSet()
        (assignedSeatIds - planSeatIds).firstOrNull()?.let { unknown ->
            validate(false) { "Seat '${unknown.value}' does not belong to seating plan '${planId.value}'" }
        }
        (planSeatIds - assignedSeatIds).firstOrNull()?.let { missing ->
            validate(false) { "Seat '${missing.value}' of seating plan '${planId.value}' has no price tier" }
        }
    }

    private fun firstDuplicate(values: List<String>): String? =
        values
            .groupingBy { it }
            .eachCount()
            .entries
            .firstOrNull { it.value > 1 }
            ?.key
}

/**
 * Domain aggregate representing a scheduled event session and its pricing configuration.
 *
 * The constructor and `copy` are private, so an illegal transition cannot be written (L01, L05): a new session
 * comes from [createDraft], a stored one from [restore], and every change goes through [reconfigure] or a
 * transition method ([startProvisioning], [markReady], [markProvisioningFailed]), each of which checks the
 * current state.
 */
@ConsistentCopyVisibility
data class Session private constructor(
    val sessionId: SessionId,
    val eventId: EventId,
    val organiserId: OrganiserId,
    val venueId: VenueId,
    val planId: PlanId,
    val state: SessionStatus,
    val startsAt: Instant,
    val endsAt: Instant?,
    val timeZone: String,
    val startsLocal: String,
    val salesOpenAt: Instant,
    val salesCloseAt: Instant,
    val priceTiers: List<PriceTier>,
    val seatPrices: List<SeatPrice>,
    /**
     * Version of the session configuration. It changes only when the configuration changes,
     * so provisioning the same configuration again uses the same version (L11).
     */
    val configurationVersion: Long,
    val version: Long,
) {
    init {
        require(configurationVersion >= 1) { "configurationVersion must be >= 1" }
        require(version >= 1) { "version must be >= 1" }
    }

    /**
     * Whether this session is public, given the publication state of its event ([eventState], `null` if the
     * event is missing): `READY` and belonging to a `PUBLISHED` event. The single definition used by the reads
     * (who may see a session, which responses may be cached) and by the writes (whether a caller who does not
     * own it gets 403 or 404, L24).
     */
    fun isPublic(eventState: EventPublicationState?): Boolean =
        state == SessionStatus.READY && eventState == EventPublicationState.PUBLISHED

    /**
     * Replaces the configuration of a `DRAFT` session after validating it against [venue] and [plan].
     * Published configuration is immutable, so any other state throws [SessionNotEditableException].
     */
    fun reconfigure(
        configuration: SessionConfiguration,
        venue: Venue,
        plan: SeatingPlan,
    ): Session {
        if (state != SessionStatus.DRAFT) {
            throw SessionNotEditableException(sessionId, state)
        }
        configuration.validateAgainst(venue, plan)
        return applying(configuration, venue)
    }

    private fun applying(
        configuration: SessionConfiguration,
        venue: Venue,
    ): Session =
        copy(
            venueId = configuration.venueId,
            planId = configuration.planId,
            startsAt = configuration.startsAt.toInstant(),
            endsAt = configuration.endsAt?.toInstant(),
            timeZone = venue.details.timeZone,
            startsLocal = localStart(configuration, venue),
            salesOpenAt = configuration.salesOpenAt,
            salesCloseAt = configuration.salesCloseAt,
            priceTiers = configuration.priceTiers.sortedBy { it.priceTierId.value },
            seatPrices = configuration.seatPrices.sortedBy { it.seatId.value },
        ).let { updated ->
            if (updated == this) updated else updated.copy(configurationVersion = configurationVersion + 1)
        }

    /**
     * Transitions the session from `DRAFT` (or a previous `FAILED` attempt)
     * into `PROVISIONING` so inventory initialization can proceed asynchronously.
     */
    fun startProvisioning(): Session {
        if (state != SessionStatus.DRAFT && state != SessionStatus.FAILED) {
            throw InvalidSessionStateTransitionException(sessionId, state, SessionStatus.PROVISIONING)
        }
        return copy(state = SessionStatus.PROVISIONING)
    }

    /**
     * Marks a `PROVISIONING` session as `READY` once Inventory & Orders has initialized its seats.
     */
    fun markReady(): Session {
        if (state != SessionStatus.PROVISIONING) {
            throw InvalidSessionStateTransitionException(sessionId, state, SessionStatus.READY)
        }
        return copy(state = SessionStatus.READY)
    }

    /**
     * Marks a `PROVISIONING` session as `FAILED` when provisioning will no longer be retried.
     */
    fun markProvisioningFailed(): Session {
        if (state != SessionStatus.PROVISIONING) {
            throw InvalidSessionStateTransitionException(sessionId, state, SessionStatus.FAILED)
        }
        return copy(state = SessionStatus.FAILED)
    }

    companion object {
        /** Local wall-clock start, without offset (e.g. `2027-07-10T21:00:00`), always with seconds. */
        private val LOCAL_START_FORMAT: DateTimeFormatter = DateTimeFormatter.ofPattern("uuuu-MM-dd'T'HH:mm:ss")

        private fun localStart(
            configuration: SessionConfiguration,
            venue: Venue,
        ): String =
            configuration.startsAt
                .atZoneSameInstant(venue.zoneId)
                .toLocalDateTime()
                .format(LOCAL_START_FORMAT)

        /**
         * Rebuilds a session that was already stored, exactly as it was saved: for the persistence and
         * idempotency adapters, never to change the state of a session. Every argument comes from a session
         * that went through [createDraft] and the transition methods.
         */
        fun restore(
            sessionId: SessionId,
            eventId: EventId,
            organiserId: OrganiserId,
            venueId: VenueId,
            planId: PlanId,
            state: SessionStatus,
            startsAt: Instant,
            endsAt: Instant?,
            timeZone: String,
            startsLocal: String,
            salesOpenAt: Instant,
            salesCloseAt: Instant,
            priceTiers: List<PriceTier>,
            seatPrices: List<SeatPrice>,
            configurationVersion: Long,
            version: Long,
        ): Session =
            Session(
                sessionId = sessionId,
                eventId = eventId,
                organiserId = organiserId,
                venueId = venueId,
                planId = planId,
                state = state,
                startsAt = startsAt,
                endsAt = endsAt,
                timeZone = timeZone,
                startsLocal = startsLocal,
                salesOpenAt = salesOpenAt,
                salesCloseAt = salesCloseAt,
                priceTiers = priceTiers,
                seatPrices = seatPrices,
                configurationVersion = configurationVersion,
                version = version,
            )

        /**
         * Creates a `DRAFT` session of [eventId] at version 1, after validating [configuration]
         * against the selected [venue] and [plan]. The time zone and local start are derived from the venue.
         */
        fun createDraft(
            sessionId: SessionId,
            eventId: EventId,
            organiserId: OrganiserId,
            configuration: SessionConfiguration,
            venue: Venue,
            plan: SeatingPlan,
        ): Session {
            configuration.validateAgainst(venue, plan)
            val startsAt = configuration.startsAt.toInstant()
            return Session(
                sessionId = sessionId,
                eventId = eventId,
                organiserId = organiserId,
                venueId = configuration.venueId,
                planId = configuration.planId,
                state = SessionStatus.DRAFT,
                startsAt = startsAt,
                endsAt = configuration.endsAt?.toInstant(),
                timeZone = venue.details.timeZone,
                startsLocal = localStart(configuration, venue),
                salesOpenAt = configuration.salesOpenAt,
                salesCloseAt = configuration.salesCloseAt,
                priceTiers = configuration.priceTiers.sortedBy { it.priceTierId.value },
                seatPrices = configuration.seatPrices.sortedBy { it.seatId.value },
                configurationVersion = 1,
                version = 1,
            )
        }
    }
}
