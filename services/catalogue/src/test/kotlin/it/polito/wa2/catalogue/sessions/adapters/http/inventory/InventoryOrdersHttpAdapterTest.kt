package it.polito.wa2.catalogue.sessions.adapters.http.inventory

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.sessions.domain.restoredWith
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.api.InternalApi
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.InventorySeat
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.Money as InventoryMoney
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.ProvisionInventoryRequest
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningRejectedException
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
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import org.mockito.kotlin.any
import org.mockito.kotlin.argumentCaptor
import org.mockito.kotlin.eq
import org.mockito.kotlin.isNull
import org.mockito.kotlin.mock
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever
import org.springframework.http.HttpStatus
import org.springframework.web.client.HttpClientErrorException

class InventoryOrdersHttpAdapterTest {
    private val seat = PlanSeat(SeatId("seat-1"), "Main", "A", "1")
    private val tier = PriceTier(PriceTierId("tier-1"), "Standard", Money.parseEur("12.00"))
    private val configuration =
        SessionConfiguration(
            venueId = VenueId("venue-1"),
            planId = PlanId("plan-1"),
            startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
            endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
            salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
            salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
            priceTiers = listOf(tier),
            seatPrices = listOf(SeatPrice(seat.seatId, tier.priceTierId)),
        )
    private val venue =
        Venue.create(
            VenueId("venue-1"),
            OrganiserId("organiser-1"),
            VenueDetails("Hall", "Turin", "Europe/Rome"),
        )
    private val plan = SeatingPlan.create(PlanId("plan-1"), VenueId("venue-1"), 1, "Main", listOf(seat))
    private val session =
        Session.createDraft(
            SessionId("session-1"),
            EventId("event-1"),
            OrganiserId("organiser-1"),
            configuration,
            venue,
            plan,
        )

    @Test
    fun `adapter maps session pricing and seat location to the generated contract model`() {
        // Arrange
        val api = mock<InternalApi>()

        // Act
        InventoryOrdersHttpAdapter(api).provisionSessionInventory(session, listOf(seat))

        val request = argumentCaptor<ProvisionInventoryRequest>()

        // Assert
        verify(api).provisionSessionInventory(eq("session-1"), request.capture(), isNull())
        assertEquals(1, request.firstValue.configurationVersion)
        assertEquals("event-1", request.firstValue.eventId)
        assertEquals("organiser-1", request.firstValue.organiserId)
        assertEquals("plan-1", request.firstValue.planId)
        assertEquals(OffsetDateTime.parse("2027-07-10T19:00:00Z"), request.firstValue.startsAt)
        assertEquals(
            InventorySeat("seat-1", "Main", "A", "1", "tier-1", InventoryMoney("12.00", InventoryMoney.CurrencyEnum.EUR)),
            request.firstValue.seats.single(),
        )
    }

    @Test
    fun `adapter rejects a seat or a price tier missing from the provisioning data`() {
        // Arrange
        val api = mock<InternalApi>()
        val adapter = InventoryOrdersHttpAdapter(api)

        // Act
        val actionUnderTest: () -> Unit = {
            adapter.provisionSessionInventory(session, emptyList())
        }

        // Assert
        assertFailsWith<IllegalStateException>(block = actionUnderTest)
        val unknownTierSession =
            session.restoredWith(
                seatPrices = listOf(SeatPrice(SeatId("seat-1"), PriceTierId("missing-tier"))),
            )

        // Act
        val actionUnderTest2: () -> Unit = {
            adapter.provisionSessionInventory(unknownTierSession, listOf(seat))
        }

        // Assert
        assertFailsWith<IllegalStateException>(block = actionUnderTest2)
    }

    @Test
    fun `adapter classifies HTTP 409 as a permanent rejection`() {
        // Arrange
        val api = mock<InternalApi>()
        whenever(api.provisionSessionInventory(eq("session-1"), any(), isNull()))
            .thenThrow(HttpClientErrorException(HttpStatus.CONFLICT))

        // Act
        val rejection =
            assertFailsWith<ProvisioningRejectedException> {
                InventoryOrdersHttpAdapter(api).provisionSessionInventory(session, listOf(seat))
            }

        // Assert
        assertEquals("Inventory & Orders rejected provisioning with HTTP 409", rejection.message)
    }
}
