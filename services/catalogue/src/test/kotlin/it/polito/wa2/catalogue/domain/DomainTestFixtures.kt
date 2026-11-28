package it.polito.wa2.catalogue.domain

import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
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
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import java.time.Instant
import java.time.OffsetDateTime

/* Canonical values of the domain tests; each test changes only the field its rule is about. */

internal val venueId = VenueId("venue-1")
internal val planId = PlanId("plan-1")
internal val eventId = EventId("event-1")
internal val organiserId = OrganiserId("organiser-1")
internal val seat = PlanSeat("seat-1", "Main", "A", "1")
internal val venue = Venue.create(venueId, organiserId, VenueDetails("Hall", "Turin", "Europe/Rome"))
internal val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))

/** A valid configuration for [venue] and [plan]: 21:00 in Turin (+02:00 in July), one seat at 12.00 EUR. */
internal fun configuration(
    startsAt: OffsetDateTime = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
    endsAt: OffsetDateTime? = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
    salesCloseAt: Instant = Instant.parse("2027-07-10T19:00:00Z"),
    tiers: List<PriceTier> = listOf(PriceTier("tier-1", "Standard", Money.parseEur("12.00"))),
    prices: List<SeatPrice> = listOf(SeatPrice("seat-1", "tier-1"))
) = SessionConfiguration(venueId, planId, startsAt, endsAt, Instant.parse("2026-01-01T10:00:00Z"), salesCloseAt, tiers, prices)

internal fun draftSession(configuration: SessionConfiguration = configuration()) =
    Session.createDraft(SessionId("session-1"), eventId, organiserId, configuration, venue, plan)
