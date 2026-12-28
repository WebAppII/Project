package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.common.domain.ResourceNotFoundException
import org.mockito.kotlin.whenever
import org.springframework.http.HttpHeaders
import org.springframework.test.web.servlet.ResultActionsDsl
import org.springframework.test.web.servlet.get
import org.springframework.test.web.servlet.post
import kotlin.test.Test

/**
 * The security headers of the hardened resource server (L24, Part 05), written by the security chain of
 * [it.polito.wa2.catalogue.Keycloak] on every response: a success, a failure of the security chain itself, and a
 * problem document of the exception advice.
 */
class SecurityHeadersWebTest : WebSliceTest() {
    @Test
    fun `a public read carries the security headers and keeps its own Cache-Control`() {
        // Arrange
        whenever(eventQueries.listPublishedEvents(null, 50)).thenReturn(Page(emptyList(), null))

        // Act
        mvc
            .get("/events")

            // Assert
            .andExpectSecurityHeaders()
            .andExpect {
                status { isOk() }
                // The default no-store of Spring Security must not replace the caching policy of the endpoint
                header { string(HttpHeaders.CACHE_CONTROL, "max-age=60, public") }
            }
    }

    @Test
    fun `a request refused by the security chain carries the security headers`() {
        // Act
        mvc
            .post("/events") {
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "Description"}""")
            }

            // Assert
            .andExpect { status { isUnauthorized() } }
            .andExpectSecurityHeaders()
    }

    @Test
    fun `a problem document of the exception advice carries the security headers`() {
        // Arrange
        whenever(eventQueries.getVisibleEvent(EventId("evt-404"), null))
            .thenThrow(ResourceNotFoundException("Event", "evt-404"))

        // Act
        mvc
            .get("/events/evt-404")

            // Assert
            .andExpect { status { isNotFound() } }
            .andExpectSecurityHeaders()
    }

    private fun ResultActionsDsl.andExpectSecurityHeaders(): ResultActionsDsl =
        andExpect {
            header {
                string("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'")
                string("Referrer-Policy", "no-referrer")
                // Defaults of Spring Security, kept by the configuration
                string("X-Content-Type-Options", "nosniff")
                string("X-Frame-Options", "DENY")
            }
        }
}
