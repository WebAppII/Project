package it.polito.wa2.catalogue.idempotency.adapters.persistence

import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.sessions.domain.Currency
import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import java.time.Instant

/**
 * Plain, serialization-friendly copy of a [Session], used by the persistence adapter to store the outcome of an idempotent
 * command as JSON and replay it later. Keeps serialisation out of the domain and of the application layer.
 */
data class SessionSnapshot(
    val sessionId: String,
    val eventId: String,
    val organiserId: String,
    val venueId: String,
    val planId: String,
    val state: String,
    val startsAt: Instant,
    val endsAt: Instant?,
    val timeZone: String,
    val startsLocal: String,
    val salesOpenAt: Instant,
    val salesCloseAt: Instant,
    val priceTiers: List<PriceTierSnapshot>,
    val seatPrices: List<SeatPriceSnapshot>,
    /** Defaults to 1 for snapshots stored before the field existed. */
    val configurationVersion: Long = 1,
    val version: Long,
) {
    data class PriceTierSnapshot(
        val priceTierId: String,
        val name: String,
        val amount: String,
        val currency: String,
    )

    data class SeatPriceSnapshot(
        val seatId: String,
        val priceTierId: String,
    )

    fun toDomain(): Session =
        Session.restore(
            sessionId = SessionId(sessionId),
            eventId = EventId(eventId),
            organiserId = OrganiserId(organiserId),
            venueId = VenueId(venueId),
            planId = PlanId(planId),
            state = SessionStatus.fromName(state),
            startsAt = startsAt,
            endsAt = endsAt,
            timeZone = timeZone,
            startsLocal = startsLocal,
            salesOpenAt = salesOpenAt,
            salesCloseAt = salesCloseAt,
            priceTiers =
                priceTiers.map {
                    PriceTier(PriceTierId(it.priceTierId), it.name, Money.parseEur(it.amount, Currency(it.currency)))
                },
            seatPrices = seatPrices.map { SeatPrice(SeatId(it.seatId), PriceTierId(it.priceTierId)) },
            configurationVersion = configurationVersion,
            version = version,
        )

    companion object {
        fun of(session: Session): SessionSnapshot =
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
                        PriceTierSnapshot(it.priceTierId.value, it.name, it.price.formattedAmount(), it.price.currency.code)
                    },
                seatPrices = session.seatPrices.map { SeatPriceSnapshot(it.seatId.value, it.priceTierId.value) },
                configurationVersion = session.configurationVersion,
                version = session.version,
            )
    }
}
