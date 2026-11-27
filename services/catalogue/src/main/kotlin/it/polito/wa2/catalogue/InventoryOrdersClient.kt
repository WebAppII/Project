package it.polito.wa2.catalogue

import org.springframework.beans.factory.annotation.Value
import org.springframework.http.HttpHeaders
import org.springframework.http.client.SimpleClientHttpRequestFactory
import org.springframework.security.oauth2.client.OAuth2AuthorizeRequest
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientManager
import org.springframework.stereotype.Component
import org.springframework.web.client.RestClient
import java.time.Duration
import java.time.OffsetDateTime

@Component
class InventoryOrdersClient(
    private val authorizedClientManager: OAuth2AuthorizedClientManager,
    @Value("\${catalogue.inventory-orders.base-url}") private val baseUrl: String,
) {
    private val restClient = RestClient.builder()
        .requestFactory(
            SimpleClientHttpRequestFactory().apply {
                setConnectTimeout(Duration.ofSeconds(2))
                setReadTimeout(Duration.ofSeconds(5))
            },
        )
        .build()

    fun provisionInventory(sessionId: String, request: ProvisionInventoryRequest) {
        val authorizedClient = authorizedClientManager.authorize(
            OAuth2AuthorizeRequest
                .withClientRegistrationId("inventory-orders")
                .principal("catalogue-service")
                .build(),
        ) ?: error("Could not obtain an Inventory & Orders service token")

        restClient
            .put()
            .uri("$baseUrl/internal/sessions/{sessionId}/inventory", sessionId)
            .header(
                HttpHeaders.AUTHORIZATION,
                "Bearer ${authorizedClient.accessToken.tokenValue}",
            )
            .body(request)
            .retrieve()
            .toBodilessEntity()
    }
}

data class ProvisionInventoryRequest(
    val configurationVersion: Int,
    val eventId: String,
    val organiserId: String,
    val venueId: String,
    val planId: String,
    val salesOpenAt: OffsetDateTime,
    val salesCloseAt: OffsetDateTime,
    val startsAt: OffsetDateTime,
    val seats: List<InventorySeat>,
)

data class InventorySeat(
    val seatId: String,
    val sector: String,
    val row: String,
    val number: String,
    val priceTierId: String,
    val unitPrice: InventoryMoney,
)

data class InventoryMoney(
    val amount: String,
    val currency: String,
)
