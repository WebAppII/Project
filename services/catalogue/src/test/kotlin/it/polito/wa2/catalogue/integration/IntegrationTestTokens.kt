package it.polito.wa2.catalogue.integration

import org.springframework.boot.test.context.TestConfiguration
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Primary
import org.springframework.security.oauth2.jwt.BadJwtException
import org.springframework.security.oauth2.jwt.Jwt
import org.springframework.security.oauth2.jwt.JwtDecoder

/**
 * Bearer tokens for the in-process integration tests, which run without Keycloak.
 *
 * Only the decoding is replaced: a token `test.<ROLE>.<subject>` becomes a JWT with that subject and realm role,
 * which then goes through the real role converter, authorization rules and ownership checks. Signature, issuer
 * and audience validation are covered by `KeycloakConfigurationTest` and by the cross-service E2E test against
 * a real Keycloak.
 */
@TestConfiguration(proxyBeanMethods = false)
class IntegrationTestTokens {
    @Bean
    @Primary
    fun integrationTestJwtDecoder(): JwtDecoder =
        JwtDecoder { token ->
            val parts = token.split('.')
            if (parts.size != 3 || parts[0] != PREFIX || parts[1].isBlank() || parts[2].isBlank()) {
                throw BadJwtException("invalid test bearer")
            }
            Jwt
                .withTokenValue(token)
                .header("alg", "none")
                .subject(parts[2])
                .claim("realm_access", mapOf("roles" to listOf(parts[1])))
                .build()
        }

    companion object {
        private const val PREFIX = "test"

        /**
         * A bearer token for [subject] holding the realm [role]. Only token68 characters are allowed in a
         * bearer token, so the parts are separated by dots and [subject] must not contain one.
         */
        fun token(role: String, subject: String): String {
            require('.' !in subject && '.' !in role) { "test token parts must not contain '.'" }
            return "$PREFIX.$role.$subject"
        }
    }
}
