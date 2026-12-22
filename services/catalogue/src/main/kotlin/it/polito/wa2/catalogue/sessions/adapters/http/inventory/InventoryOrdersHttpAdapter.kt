package it.polito.wa2.catalogue.sessions.adapters.http.inventory

import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.api.InternalApi
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.InventorySeat
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.Money
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.ProvisionInventoryRequest
import it.polito.wa2.catalogue.sessions.application.ports.InventoryProvisioningPort
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningRejectedException
import it.polito.wa2.catalogue.sessions.domain.Session
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneOffset
import org.springframework.stereotype.Component
import org.springframework.web.client.HttpClientErrorException

/**
 * HTTP adapter for [InventoryProvisioningPort] using [InternalApi], generated from
 * the Inventory & Orders OpenAPI contract (L14).
 * Both `201 Created` and `200 OK` are successful. The adapter reports `4xx`
 * responses as permanent rejections. The outbox worker retries transient
 * failures with backoff because the provisioning PUT is idempotent (L13).
 */
@Component
class InventoryOrdersHttpAdapter(
    private val inventoryOrdersApi: InternalApi,
) : InventoryProvisioningPort {
    override fun provisionSessionInventory(
        session: Session,
        seats: List<PlanSeat>,
    ) {
        // The API version header is set once on the client (InventoryOrdersClientConfig)
        val request = session.toProvisionRequest(seats)
        try {
            inventoryOrdersApi.provisionSessionInventory(session.sessionId.value, request, null)
        } catch (ex: HttpClientErrorException) {
            throw ProvisioningRejectedException(ex.statusCode.value(), ex)
        }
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
                val seat =
                    seatsById[seatPrice.seatId]
                        ?: error("Seat '${seatPrice.seatId.value}' does not belong to plan '${planId.value}'")
                val tier =
                    tiersById[seatPrice.priceTierId]
                        ?: error("Price tier '${seatPrice.priceTierId.value}' not found for session '${sessionId.value}'")
                InventorySeat(
                    seat.seatId.value,
                    seat.sector,
                    seat.row,
                    seat.number,
                    tier.priceTierId.value,
                    Money(tier.price.formattedAmount(), Money.CurrencyEnum.fromValue(tier.price.currency.code)),
                )
            },
        )
    }

    private fun Instant.utc(): OffsetDateTime = atOffset(ZoneOffset.UTC)
}
