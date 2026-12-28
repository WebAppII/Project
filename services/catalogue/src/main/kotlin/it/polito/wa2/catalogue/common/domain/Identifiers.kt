package it.polito.wa2.catalogue.common.domain

/*
 * Identifiers shared by several features (events, venues, seating plans, sessions): kept here so that no feature
 * depends on the domain package of another one just to name a resource.
 */

/** Strongly-typed identifier for an event. */
@JvmInline
value class EventId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "eventId must not be blank" }
    }
}

/** Strongly-typed identifier for an organiser. */
@JvmInline
value class OrganiserId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "organiserId must not be blank" }
    }
}

/** Strongly-typed identifier for a venue. */
@JvmInline
value class VenueId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "venueId must not be blank" }
    }
}

/** Strongly-typed identifier for a seating plan. */
@JvmInline
value class PlanId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "planId must not be blank" }
    }
}

/** Strongly-typed identifier for a seat within a seating plan, shared by the plans and the seat prices of a session. */
@JvmInline
value class SeatId(
    val value: String,
) {
    init {
        require(value.isNotBlank()) { "seatId must not be blank" }
    }
}
