package it.polito.wa2.catalogue.adapters.outbound.http.inventory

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
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import org.mockito.kotlin.any
import org.mockito.kotlin.mock
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever

class InventoryOrdersHttpAdapterTest {
    private val seat = PlanSeat("seat-1", "Main", "A", "1")
    private val tier = PriceTier("tier-1", "Standard", Money.parseEur("12.00"))
    private val configuration = SessionConfiguration(
        venueId = VenueId("venue-1"),
        planId = PlanId("plan-1"),
        startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
        endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
        salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
        salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
        priceTiers = listOf(tier),
        seatPrices = listOf(SeatPrice(seat.seatId, tier.priceTierId))
    )
    private val venue = Venue.create(
        VenueId("venue-1"),
        OrganiserId("organiser-1"),
        VenueDetails("Hall", "Turin", "Europe/Rome")
    )
    private val plan = SeatingPlan.create(PlanId("plan-1"), VenueId("venue-1"), 1, "Main", listOf(seat))
    private val session = Session.createDraft(
        SessionId("session-1"),
        EventId("event-1"),
        OrganiserId("organiser-1"),
        configuration,
        venue,
        plan
    )

    @Test
    fun `adapter maps session pricing and seat location to the inventory contract`() {
        val api = mock<InventoryOrdersApi>()
        whenever(api.provisionSessionInventory(any(), any())).thenReturn(org.springframework.http.ResponseEntity.ok().build())

        InventoryOrdersHttpAdapter(api).provisionSessionInventory(session, listOf(seat))

        val request = org.mockito.kotlin.argumentCaptor<ProvisionInventoryRequest>()
        verify(api).provisionSessionInventory(org.mockito.kotlin.eq("session-1"), request.capture())
        assertEquals(1, request.firstValue.configurationVersion)
        assertEquals("event-1", request.firstValue.eventId)
        assertEquals("organiser-1", request.firstValue.organiserId)
        assertEquals("venue-1", request.firstValue.venueId)
        assertEquals("plan-1", request.firstValue.planId)
        assertEquals(
            InventorySeatRequest("seat-1", "Main", "A", "1", "tier-1", MoneyRequest("12.00", "EUR")),
            request.firstValue.seats.single()
        )
    }

    @Test
    fun `adapter rejects a seat or a price tier missing from the provisioning data`() {
        val api = mock<InventoryOrdersApi>()
        val adapter = InventoryOrdersHttpAdapter(api)
        assertFailsWith<IllegalStateException> {
            adapter.provisionSessionInventory(session, emptyList())
        }
        val unknownTierSession = session.copy(
            seatPrices = listOf(SeatPrice("seat-1", "missing-tier"))
        )
        assertFailsWith<IllegalStateException> {
            adapter.provisionSessionInventory(unknownTierSession, listOf(seat))
        }
    }
}
