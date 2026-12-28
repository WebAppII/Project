package it.polito.wa2.catalogue.common.domain

import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import java.time.Instant
import java.time.OffsetDateTime

/* Canonical values of the domain tests; each test changes only the field its rule is about. */

internal val venueId = VenueId("venue-1")
internal val planId = PlanId("plan-1")
internal val eventId = EventId("event-1")
internal val organiserId = OrganiserId("organiser-1")
internal val seat = PlanSeat(SeatId("seat-1"), "Main", "A", "1")
internal val venue = Venue.create(venueId, organiserId, VenueDetails("Hall", "Turin", "Europe/Rome"))
internal val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))

/** A valid configuration for [venue] and [plan]: 21:00 in Turin (+02:00 in July), one seat at 12.00 EUR. */
internal fun configuration(
    startsAt: OffsetDateTime = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
    endsAt: OffsetDateTime? = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
    salesCloseAt: Instant = Instant.parse("2027-07-10T19:00:00Z"),
    tiers: List<PriceTier> = listOf(PriceTier(PriceTierId("tier-1"), "Standard", Money.parseEur("12.00"))),
    prices: List<SeatPrice> = listOf(SeatPrice(SeatId("seat-1"), PriceTierId("tier-1")))
) = SessionConfiguration(venueId, planId, startsAt, endsAt, Instant.parse("2026-01-01T10:00:00Z"), salesCloseAt, tiers, prices)

internal fun draftSession(configuration: SessionConfiguration = configuration()) =
    Session.createDraft(SessionId("session-1"), eventId, organiserId, configuration, venue, plan)
