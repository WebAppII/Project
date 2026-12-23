package it.polito.wa2.catalogue.config

import java.time.Duration
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import org.springframework.http.HttpHeaders
import org.springframework.util.unit.DataSize
import org.springframework.web.servlet.config.annotation.CorsRegistry

class CataloguePropertiesTest {

    @Test
    fun `a lease equal to the combined outbound timeouts is rejected`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val error = assertFailsWith<IllegalArgumentException> {
            CatalogueProperties(
                inventoryOrders = CatalogueProperties.InventoryOrders("http://inventory"),
                provisioningWorker = CatalogueProperties.ProvisioningWorker(
                    lease = Duration.ofSeconds(7),
                ),
            )
        }

        // Assert
        assertTrue(error.message.orEmpty().contains("catalogue.provisioning-worker.lease"))
    }
    @Test
    fun `a purge statement timeout that would disable the timeout is rejected`() {
        // Arrange (inline inputs or shared fixtures)

        listOf(Duration.ZERO, Duration.ofSeconds(-1)).forEach { timeout ->

            // Act
            val actionUnderTest: () -> Unit = {
                CatalogueProperties.Idempotency(purgeStatementTimeout = timeout)
            }

            // Assert
            val error = assertFailsWith<IllegalArgumentException>(block = actionUnderTest)

            assertTrue(error.message.orEmpty().contains("catalogue.idempotency.purge-statement-timeout"))
        }
    }

    @Test
    fun `configuration defaults are available and CORS is disabled for an empty origin list`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val properties = CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))

        // Assert
        assertEquals("http://inventory", properties.inventoryOrders.baseUrl)
        assertEquals(Duration.ofSeconds(2), properties.inventoryOrders.connectTimeout)
        assertEquals(Duration.ofSeconds(5), properties.inventoryOrders.readTimeout)
        assertEquals(1000L, properties.provisioningWorker.fixedDelayMs)
        assertEquals(5, properties.provisioningWorker.maxAttempts)
        assertEquals(Duration.ofSeconds(30), properties.provisioningWorker.lease)
        assertEquals(Duration.ofSeconds(60), properties.provisioningWorker.maxBackoff)
        assertEquals(Duration.ofHours(24), properties.idempotency.retention)
        assertEquals(3_600_000L, properties.idempotency.purgeFixedDelayMs)
        assertEquals(Duration.ofSeconds(30), properties.idempotency.purgeStatementTimeout)
        assertTrue(properties.cors.allowedOriginPatterns.isEmpty())
        assertEquals(Duration.ofHours(1), properties.cors.maxAge)
        assertEquals(DataSize.ofMegabytes(1), properties.http.maxRequestBody)

        val registry = TestCorsRegistry()
        CorsConfig(properties).addCorsMappings(registry)
        assertTrue(registry.configurations().isEmpty())
    }

    @Test
    fun `CORS exposes API headers and disables credentials for configured origins`() {
        // Arrange
        val properties = CatalogueProperties(
            CatalogueProperties.InventoryOrders("http://inventory"),
            cors = CatalogueProperties.Cors(
                allowedOriginPatterns = listOf("https://*.example.test"),
                maxAge = Duration.ofMinutes(5)
            )
        )
        val registry = TestCorsRegistry()
        CorsConfig(properties).addCorsMappings(registry)

        // Act
        val cors = registry.configurations().getValue("/**")

        // Assert
        assertEquals(listOf("https://*.example.test"), cors.allowedOriginPatterns.orEmpty())
        assertEquals(listOf("GET", "POST", "PUT", "DELETE", "OPTIONS"), cors.allowedMethods.orEmpty())
        assertTrue(cors.allowedHeaders.orEmpty().containsAll(listOf(HttpHeaders.AUTHORIZATION, "X-API-Version", "Idempotency-Key")))
        assertTrue(cors.exposedHeaders.orEmpty().containsAll(listOf(HttpHeaders.ETAG, HttpHeaders.LOCATION, "X-Request-Id")))
        assertEquals(false, cors.allowCredentials)
        assertEquals(300L, cors.maxAge)
    }

    private class TestCorsRegistry : CorsRegistry() {
        fun configurations() = corsConfigurations
    }
}
