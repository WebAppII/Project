package it.polito.wa2.catalogue.adapters.outbound.http.inventory

import it.polito.wa2.catalogue.adapters.outbound.http.inventory.generated.api.InternalApi
import it.polito.wa2.catalogue.adapters.outbound.http.inventory.generated.model.InventorySeat
import it.polito.wa2.catalogue.adapters.outbound.http.inventory.generated.model.Money
import it.polito.wa2.catalogue.adapters.outbound.http.inventory.generated.model.ProvisionInventoryRequest
import it.polito.wa2.catalogue.application.ports.outbound.InventoryProvisioningPort
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.Session
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneOffset
import org.springframework.stereotype.Component

/**
 * HTTP adapter implementing [InventoryProvisioningPort] through [InternalApi], the client generated from the
 * OpenAPI document of Inventory & Orders (L14). Both `201 Created` and `200 OK` (identical retry) are success;
 * any other status throws, and the outbox worker retries with backoff (PUT is idempotent, so retrying is safe).
 */
@Component
class InventoryOrdersHttpAdapter(
    private val inventoryOrdersApi: InternalApi
) : InventoryProvisioningPort {

    override fun provisionSessionInventory(session: Session, seats: List<PlanSeat>) {
        // The API version header is set once on the client (InventoryOrdersClientConfig)
        inventoryOrdersApi.provisionSessionInventory(session.sessionId.value, session.toProvisionRequest(seats), null)
    }

    private fun Session.toProvisionRequest(planSeats: List<PlanSeat>): ProvisionInventoryRequest {
        val tiersById = priceTiers.associateBy { it.priceTierId }
        val seatsById = planSeats.associateBy { it.seatId }
        return ProvisionInventoryRequest(
            // Changes only with the configuration: re-provisioning after a FAILED attempt sends the same
            // payload, so Inventory & Orders answers 200 instead of 409 if it had already stored it
            Math.toIntExact(configurationVersion),
            eventId.value,
            organiserId.value,
            venueId.value,
            planId.value,
            salesOpenAt.utc(),
            salesCloseAt.utc(),
            startsAt.utc(),
            seatPrices.map { seatPrice ->
                val seat = seatsById[seatPrice.seatId]
                    ?: error("Seat '${seatPrice.seatId}' does not belong to plan '${planId.value}'")
                val tier = tiersById[seatPrice.priceTierId]
                    ?: error("Price tier '${seatPrice.priceTierId}' not found for session '${sessionId.value}'")
                InventorySeat(
                    seat.seatId,
                    seat.sector,
                    seat.row,
                    seat.number,
                    tier.priceTierId,
                    Money(tier.price.formattedAmount(), Money.CurrencyEnum.fromValue(tier.price.currency))
                )
            }
        )
    }

    private fun Instant.utc(): OffsetDateTime = atOffset(ZoneOffset.UTC)
}
