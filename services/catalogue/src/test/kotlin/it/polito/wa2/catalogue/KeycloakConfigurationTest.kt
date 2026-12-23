package it.polito.wa2.catalogue

import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import org.mockito.kotlin.mock
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientService
import org.springframework.security.oauth2.client.registration.ClientRegistrationRepository
import org.springframework.security.oauth2.jwt.Jwt

class KeycloakConfigurationTest {
    private val keycloak = Keycloak(
        issuerUri = "https://issuer.example/realms/ticketing",
        jwkSetUri = "https://issuer.example/keys",
        catalogueAudience = "catalogue"
    )

    @Test
    fun `JWT decoder and client credentials manager are configured`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = keycloak.jwtDecoder()

        // Assert
        assertNotNull(actualValue)
        assertNotNull(
            keycloak.authorizedClientManager(
                mock<ClientRegistrationRepository>(),
                mock<OAuth2AuthorizedClientService>()
            )
        )
    }

    @Test
    fun `JWT converter maps string realm roles and ignores malformed role claims`() {
        // Arrange
        val converter = keycloak.jwtAuthenticationConverter()

        // Act
        val valid = converter.convert(jwt(mapOf("realm_access" to mapOf("roles" to listOf("ORGANIZER", 42, "ADMIN")))))

        // Assert
        assertEquals(
            setOf("FACTOR_BEARER", "ROLE_ORGANIZER", "ROLE_ADMIN"),
            valid.authorities.map { it.authority }.toSet()
        )

        val missing = converter.convert(jwt(emptyMap()))
        assertEquals(setOf("FACTOR_BEARER"), missing.authorities.map { it.authority }.toSet())
        val malformedRealm = converter.convert(jwt(mapOf("realm_access" to "not-an-object")))
        assertEquals(setOf("FACTOR_BEARER"), malformedRealm.authorities.map { it.authority }.toSet())
        val malformedRoles = converter.convert(jwt(mapOf("realm_access" to mapOf("roles" to "ORGANIZER"))))
        assertEquals(setOf("FACTOR_BEARER"), malformedRoles.authorities.map { it.authority }.toSet())
    }

    @Test
    fun `audience validator accepts the configured audience and rejects absent audience`() {
        // Arrange
        val validator = AudienceValidator("catalogue")

        // Act
        val accepted = validator.validate(jwt(emptyMap(), listOf("catalogue", "other")))
        val rejected = validator.validate(jwt(emptyMap(), listOf("other")))
        val noAudience = Jwt.withTokenValue("token-without-audience")
            .header("alg", "RS256")
            .issuer("https://issuer.example/realms/ticketing")
            .issuedAt(Instant.parse("2026-01-01T00:00:00Z"))
            .expiresAt(Instant.parse("2027-01-01T00:00:00Z"))
            .build()

        // Assert
        assertFalse(accepted.hasErrors())
        assertTrue(rejected.hasErrors())
        assertTrue(validator.validate(noAudience).hasErrors())
        assertEquals("invalid_token", rejected.errors.single().errorCode)
    }

    private fun jwt(
        claims: Map<String, Any>,
        audience: List<String> = emptyList()
    ) = Jwt.withTokenValue("token")
        .header("alg", "RS256")
        .issuer("https://issuer.example/realms/ticketing")
        .audience(audience)
        .issuedAt(Instant.parse("2026-01-01T00:00:00Z"))
        .expiresAt(Instant.parse("2027-01-01T00:00:00Z"))
        .claims { it.putAll(claims) }
        .build()
}
