package it.polito.wa2.catalogue.config

import kotlin.test.assertEquals
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows
import org.springframework.mock.env.MockEnvironment

class RequiredSecretsTest {

    private val clientSecret = "spring.security.oauth2.client.registration.inventory-orders.client-secret"
    private val dbPassword = "spring.datasource.password"

    @Test
    fun `secrets provided by the environment pass`() {
        // Arrange
        val environment = MockEnvironment()
            .withProperty("CATALOGUE_CLIENT_SECRET", "s")
            .withProperty(clientSecret, "\${CATALOGUE_CLIENT_SECRET}")
            .withProperty(dbPassword, "pw")

        // Act + Assert
        RequiredSecrets.verify(environment)
    }

    @Test
    fun `an unresolved placeholder, a blank value or a missing property stops the start-up naming every variable`() {
        // Arrange
        val environment = MockEnvironment()
            .withProperty(clientSecret, "\${CATALOGUE_CLIENT_SECRET}")
            .withProperty(dbPassword, " ")

        // Act
        val error = assertThrows<IllegalStateException> { RequiredSecrets.verify(environment) }

        // Assert
        assertEquals("Missing required secrets: set CATALOGUE_CLIENT_SECRET, CATALOGUE_DB_PASSWORD", error.message)
        assertThrows<IllegalStateException> { RequiredSecrets.verify(MockEnvironment()) }
    }
}
