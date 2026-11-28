package it.polito.wa2.catalogue.adapters.outbound.http.inventory

import com.sun.net.httpserver.HttpServer
import it.polito.wa2.catalogue.config.CatalogueProperties
import kotlin.test.assertFailsWith
import kotlin.test.Test
import kotlin.test.assertEquals
import org.slf4j.MDC
import org.springframework.security.oauth2.client.OAuth2AuthorizeRequest
import org.springframework.security.oauth2.client.OAuth2AuthorizedClient
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientManager
import org.springframework.security.oauth2.client.registration.ClientRegistration
import org.springframework.security.oauth2.core.AuthorizationGrantType
import org.springframework.security.oauth2.core.ClientAuthenticationMethod
import org.springframework.security.oauth2.core.OAuth2AccessToken
import java.net.InetSocketAddress
import java.time.Instant
import java.util.concurrent.atomic.AtomicReference

class InventoryOrdersClientConfigTest {

    @Test
    fun `adds client credentials token to inventory request`() {
        val authorizationHeader = AtomicReference<String>()
        val requestIdHeader = AtomicReference<String>()
        val requestBody = AtomicReference<String>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            requestBody.set(exchange.requestBody.use { it.readBytes().decodeToString() })
            authorizationHeader.set(exchange.requestHeaders.getFirst("Authorization"))
            requestIdHeader.set(exchange.requestHeaders.getFirst("X-Request-Id"))
            exchange.sendResponseHeaders(204, -1)
            exchange.close()
        }
        server.start()

        try {
            val properties = CatalogueProperties(
                inventoryOrders = CatalogueProperties.InventoryOrders(
                    baseUrl = "http://127.0.0.1:${server.address.port}"
                )
            )
            val api = InventoryOrdersClientConfig().inventoryOrdersApi(
                properties,
                TestAuthorizedClientManager()
            )

            val request = ProvisionInventoryRequest(
                configurationVersion = 1,
                eventId = "evt_test",
                organiserId = "organiser_test",
                venueId = "ven_test",
                planId = "plan_test",
                salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
                salesCloseAt = Instant.parse("2027-01-01T10:00:00Z"),
                startsAt = Instant.parse("2027-01-01T12:00:00Z"),
                seats = listOf(
                    InventorySeatRequest(
                        "seat_test",
                        "Main",
                        "A",
                        "1",
                        "standard",
                        MoneyRequest("12.00", "EUR")
                    )
                )
            )
            assertEquals(
                listOf("seat_test", "Main", "A", "1", "standard", MoneyRequest("12.00", "EUR")),
                listOf(
                    request.seats.single().seatId,
                    request.seats.single().sector,
                    request.seats.single().row,
                    request.seats.single().number,
                    request.seats.single().priceTierId,
                    request.seats.single().unitPrice
                )
            )
            assertEquals(listOf("12.00", "EUR"), listOf(request.seats.single().unitPrice.amount, request.seats.single().unitPrice.currency))
            MDC.put("requestId", "catalogue-request-1")
            api.provisionSessionInventory(
                "ses_test",
                request
            )

            assertEquals("Bearer test-access-token", authorizationHeader.get())
            assertEquals("catalogue-request-1", requestIdHeader.get())
            assertEquals(true, requestBody.get().contains("\"seatId\":\"seat_test\""))
            MDC.remove("requestId")

            val tokenlessApi = InventoryOrdersClientConfig().inventoryOrdersApi(
                properties,
                object : OAuth2AuthorizedClientManager {
                    override fun authorize(authorizeRequest: OAuth2AuthorizeRequest): OAuth2AuthorizedClient? = null
                }
            )
            assertFailsWith<IllegalStateException> {
                tokenlessApi.provisionSessionInventory("ses_test", request)
            }
        } finally {
            MDC.remove("requestId")
            server.stop(0)
        }
    }

    private class TestAuthorizedClientManager : OAuth2AuthorizedClientManager {
        private val registration = ClientRegistration
            .withRegistrationId("inventory-orders")
            .clientId("catalogue-service")
            .clientSecret("test-secret")
            .clientAuthenticationMethod(ClientAuthenticationMethod.CLIENT_SECRET_BASIC)
            .authorizationGrantType(AuthorizationGrantType.CLIENT_CREDENTIALS)
            .tokenUri("http://localhost/token")
            .build()

        private val accessToken = OAuth2AccessToken(
            OAuth2AccessToken.TokenType.BEARER,
            "test-access-token",
            Instant.now(),
            Instant.now().plusSeconds(60)
        )

        override fun authorize(authorizeRequest: OAuth2AuthorizeRequest): OAuth2AuthorizedClient =
            OAuth2AuthorizedClient(registration, "catalogue-service", accessToken)
    }
}
