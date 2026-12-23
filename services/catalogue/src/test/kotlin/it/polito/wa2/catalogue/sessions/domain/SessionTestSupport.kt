package it.polito.wa2.catalogue.sessions.domain

import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import java.time.Instant

/**
 * The tests' stand-in for `copy`, which [Session] keeps private: this session as a stored one with some fields
 * replaced, rebuilt through [Session.restore] as the persistence adapter would load it. A test uses it to start
 * from a state (e.g. `READY`) without going through the transitions that lead there.
 */
internal fun Session.restoredWith(
    sessionId: SessionId = this.sessionId,
    eventId: EventId = this.eventId,
    organiserId: OrganiserId = this.organiserId,
    venueId: VenueId = this.venueId,
    planId: PlanId = this.planId,
    state: SessionStatus = this.state,
    startsAt: Instant = this.startsAt,
    endsAt: Instant? = this.endsAt,
    timeZone: String = this.timeZone,
    startsLocal: String = this.startsLocal,
    salesOpenAt: Instant = this.salesOpenAt,
    salesCloseAt: Instant = this.salesCloseAt,
    priceTiers: List<PriceTier> = this.priceTiers,
    seatPrices: List<SeatPrice> = this.seatPrices,
    configurationVersion: Long = this.configurationVersion,
    version: Long = this.version,
): Session =
    Session.restore(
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
