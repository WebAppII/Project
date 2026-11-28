package it.polito.wa2.catalogue

import org.junit.jupiter.api.Test
import org.springframework.boot.webmvc.test.autoconfigure.AutoConfigureMockMvc
import org.springframework.boot.test.context.SpringBootTest
import org.springframework.boot.test.context.TestConfiguration
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Import
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.http.HttpHeaders
import org.springframework.security.oauth2.jwt.Jwt
import org.springframework.security.oauth2.jwt.JwtDecoder
import org.springframework.security.oauth2.jwt.BadJwtException
import org.springframework.test.web.servlet.MockMvc
import org.springframework.test.web.servlet.request.MockMvcRequestBuilders.post
import kotlin.test.assertEquals
import kotlin.test.assertTrue

@SpringBootTest
@AutoConfigureMockMvc
@Import(TestcontainersConfiguration::class, KeycloakSecurityIntegrationTest.DecoderConfiguration::class)
class KeycloakSecurityIntegrationTest @Autowired constructor(
    private val mockMvc: MockMvc
) {
    @Test
    fun `security chain returns problem documents for anonymous denied and invalid bearer requests`() {
        val anonymous = mockMvc.perform(post("/events")).andReturn().response
        assertEquals(401, anonymous.status)
        assertTrue(anonymous.contentAsString.contains("\"code\":\"unauthorized\""))

        val forbidden = mockMvc.perform(
            post("/events").header(HttpHeaders.AUTHORIZATION, "Bearer no-role")
        ).andReturn().response
        assertEquals(403, forbidden.status)
        assertTrue(forbidden.contentAsString.contains("\"code\":\"forbidden\""))

        val invalid = mockMvc.perform(
            post("/events").header(HttpHeaders.AUTHORIZATION, "Bearer invalid")
        ).andReturn().response
        assertEquals(401, invalid.status)
        assertTrue(invalid.contentAsString.contains("\"code\":\"unauthorized\""))
    }

    @TestConfiguration
    class DecoderConfiguration {
        @Bean
        @org.springframework.context.annotation.Primary
        fun testJwtDecoder(): JwtDecoder = JwtDecoder { token ->
            if (token == "invalid") throw BadJwtException("invalid test bearer")
            val roles = if (token == "organizer") listOf("ORGANIZER") else listOf("VIEWER")
            Jwt.withTokenValue(token)
                .header("alg", "none")
                .claim("sub", "test-user")
                .claim("realm_access", mapOf("roles" to roles))
                .build()
        }
    }
}
