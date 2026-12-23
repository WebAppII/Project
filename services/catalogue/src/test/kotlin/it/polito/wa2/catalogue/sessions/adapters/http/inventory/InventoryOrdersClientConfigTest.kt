package it.polito.wa2.catalogue.sessions.adapters.http.inventory

import ch.qos.logback.classic.Level
import ch.qos.logback.classic.Logger
import ch.qos.logback.classic.spi.ILoggingEvent
import ch.qos.logback.core.read.ListAppender
import com.sun.net.httpserver.HttpServer
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.contract.Contracts
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.api.InternalApi
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.InventorySeat
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.Money
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.model.ProvisionInventoryRequest
import org.slf4j.LoggerFactory
import org.slf4j.MDC
import org.springframework.security.oauth2.client.OAuth2AuthorizeRequest
import org.springframework.security.oauth2.client.OAuth2AuthorizedClient
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientManager
import org.springframework.security.oauth2.client.registration.ClientRegistration
import org.springframework.security.oauth2.core.AuthorizationGrantType
import org.springframework.security.oauth2.core.ClientAuthenticationMethod
import org.springframework.security.oauth2.core.OAuth2AccessToken
import org.springframework.web.client.HttpServerErrorException
import org.springframework.web.client.ResourceAccessException
import java.net.InetSocketAddress
import java.time.Duration
import java.time.Instant
import java.time.OffsetDateTime
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/**
 * Tests the configured Inventory & Orders client against a local HTTP stub (L22).
 * Uses a stubbed token provider and exercises serialization, headers, server errors,
 * and the read timeout through the real HTTP client.
 */
class InventoryOrdersClientConfigTest {
    private val received = CopyOnWriteArrayList<ReceivedRequest>()
    private var server: HttpServer? = null

    @AfterTest
    fun stopStub() {
        server?.stop(0)
        MDC.remove("requestId")
    }

    @Test
    fun `a provisioning call carries the service token, the API version and the request id`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY))
        MDC.put("requestId", "catalogue-request-1")

        // Act
        api.provisionSessionInventory("ses_test", REQUEST, null)

        val request = received.single()

        // Assert
        assertEquals("PUT", request.method)
        assertEquals("/internal/sessions/ses_test/inventory", request.path)
        assertEquals("Bearer test-access-token", request.headers["Authorization"])
        assertEquals("1.0", request.headers["X-api-version"])
        assertEquals("catalogue-request-1", request.headers["X-request-id"])
    }

    @Test
    fun `the body sent on the wire matches the provisioning request of the inventory contract`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY))

        // Act
        api.provisionSessionInventory("ses_test", REQUEST, null)

        val request = received.single()

        // Assert
        Contracts.inventoryOrders.verifyRequestBody(request.method, request.path, request.headers["Content-type"], request.body)
    }

    @Test
    fun `without a service token the call fails before reaching Inventory`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY), tokens = { null })

        // Act
        val actionUnderTest: () -> Unit = { api.provisionSessionInventory("ses_test", REQUEST, null) }

        // Assert
        assertFailsWith<IllegalStateException>(block = actionUnderTest)
        assertTrue(received.isEmpty())
    }

    @Test
    fun `a server error of Inventory is reported to the caller as a failure`() {
        // Arrange
        val api = client(stub(500, """{"type":"about:blank","title":"Internal Server Error","status":500}"""))

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { api.provisionSessionInventory("ses_test", REQUEST, null) }

        // Assert
        assertFailsWith<HttpServerErrorException>(block = actionUnderTest)
    }

    @Test
    fun `a response slower than the read timeout is abandoned`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY, delay = Duration.ofSeconds(2)), readTimeout = Duration.ofMillis(200))

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { api.provisionSessionInventory("ses_test", REQUEST, null) }

        // Assert
        assertFailsWith<ResourceAccessException>(block = actionUnderTest)
    }

    // ---------------------------------------------------------------- call logging

    @Test
    fun `a call is logged before and after with its status and duration`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY))
        MDC.put("requestId", "catalogue-request-1")

        // Act
        val records = callLogsOf { api.provisionSessionInventory("ses_test", REQUEST, null) }

        // Assert
        assertEquals(2, records.size)
        assertEquals("Inventory & Orders call: PUT /internal/sessions/ses_test/inventory", records[0].formattedMessage)
        assertMatches(Regex("Inventory & Orders call: PUT /internal/sessions/ses_test/inventory answered 201 in \\d+ ms"), records[1])
        assertEquals(listOf("catalogue-request-1", "catalogue-request-1"), records.map { it.mdcPropertyMap["requestId"] })
    }

    @Test
    fun `an error status is logged with the status`() {
        // Arrange
        val api = client(stub(500, """{"type":"about:blank","title":"Internal Server Error","status":500}"""))

        // Act
        val records = callLogsOf { runCatching { api.provisionSessionInventory("ses_test", REQUEST, null) } }

        // Assert
        assertMatches(Regex(".* answered 500 in \\d+ ms"), records.last())
    }

    @Test
    fun `a timeout is logged at WARN with its duration`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY, delay = Duration.ofSeconds(2)), readTimeout = Duration.ofMillis(200))

        val records = callLogsOf { runCatching { api.provisionSessionInventory("ses_test", REQUEST, null) } }

        // Act
        val failure = records.last()

        // Assert
        assertEquals(Level.WARN, failure.level)
        assertMatches(Regex("Inventory & Orders call: PUT /internal/sessions/ses_test/inventory failed after \\d+ ms: .+"), failure)
    }

    @Test
    fun `the service token is never logged`() {
        // Arrange
        val api = client(stub(201, CREATED_BODY))

        // Act
        val records = callLogsOf { api.provisionSessionInventory("ses_test", REQUEST, null) }

        // Assert
        assertTrue(records.none { it.formattedMessage.contains("test-access-token") })
    }

    private fun callLogsOf(action: () -> Unit): List<ILoggingEvent> {
        val records = ListAppender<ILoggingEvent>().apply { start() }
        val logger = LoggerFactory.getLogger(InventoryOrdersClientConfig::class.java) as Logger
        logger.addAppender(records)
        try {
            action()
        } finally {
            logger.detachAppender(records)
        }
        return records.list
    }

    private fun assertMatches(pattern: Regex, record: ILoggingEvent) =
        assertTrue(record.formattedMessage.matches(pattern), record.formattedMessage)

    // ---------------------------------------------------------------- helpers

    private data class ReceivedRequest(
        val method: String,
        val path: String,
        val headers: Map<String, String>,
        val body: String,
    )

    private fun stub(
        status: Int,
        body: String,
        delay: Duration = Duration.ZERO,
    ): Int {
        val stub = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        stub.createContext("/") { exchange ->
            received +=
                ReceivedRequest(
                    exchange.requestMethod,
                    exchange.requestURI.path,
                    exchange.requestHeaders.mapValues { it.value.first() },
                    exchange.requestBody.use { it.readBytes().decodeToString() },
                )
            Thread.sleep(delay.toMillis())
            val bytes = body.toByteArray()
            exchange.responseHeaders.add("Content-Type", if (status >= 400) "application/problem+json" else "application/json")
            exchange.sendResponseHeaders(status, bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        stub.start()
        server = stub
        return stub.address.port
    }

    private fun client(
        port: Int,
        tokens: () -> OAuth2AuthorizedClient? = ::serviceToken,
        readTimeout: Duration = Duration.ofSeconds(5),
    ): InternalApi {
        val properties =
            CatalogueProperties(
                inventoryOrders =
                    CatalogueProperties.InventoryOrders(
                        baseUrl = "http://127.0.0.1:$port",
                        readTimeout = readTimeout,
                    ),
            )
        return InventoryOrdersClientConfig().inventoryOrdersApi(properties, OAuth2AuthorizedClientManager { tokens() })
    }

    private fun serviceToken(): OAuth2AuthorizedClient {
        val registration =
            ClientRegistration
                .withRegistrationId("inventory-orders")
                .clientId("catalogue-service")
                .clientSecret("test-secret")
                .clientAuthenticationMethod(ClientAuthenticationMethod.CLIENT_SECRET_BASIC)
                .authorizationGrantType(AuthorizationGrantType.CLIENT_CREDENTIALS)
                .tokenUri("http://localhost/token")
                .build()
        val token =
            OAuth2AccessToken(
                OAuth2AccessToken.TokenType.BEARER,
                "test-access-token",
                Instant.parse("2026-01-01T00:00:00Z"),
                Instant.parse("2100-01-01T00:00:00Z"),
            )
        return OAuth2AuthorizedClient(registration, "catalogue-service", token)
    }

    private companion object {
        val REQUEST =
            ProvisionInventoryRequest(
                1,
                "evt_test",
                "organiser_test",
                "ven_test",
                "plan_test",
                OffsetDateTime.parse("2026-01-01T10:00:00Z"),
                OffsetDateTime.parse("2027-01-01T10:00:00Z"),
                OffsetDateTime.parse("2027-01-01T12:00:00Z"),
                listOf(InventorySeat("seat_test", "Main", "A", "1", "standard", Money("12.00", Money.CurrencyEnum.EUR))),
            )
        const val CREATED_BODY = """{"sessionId":"ses_test","configurationVersion":1,"state":"READY"}"""
    }
}
