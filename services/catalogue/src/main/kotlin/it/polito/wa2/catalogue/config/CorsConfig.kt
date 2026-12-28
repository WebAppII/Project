package it.polito.wa2.catalogue.config

import org.springframework.context.annotation.Configuration
import org.springframework.http.HttpHeaders
import org.springframework.web.servlet.config.annotation.CorsRegistry
import org.springframework.web.servlet.config.annotation.WebMvcConfigurer

/**
 * Lets the browser frontend call the API from another origin. Requests carry custom headers
 * (`X-API-Version`, `Idempotency-Key`, `If-Match`), so browsers send a preflight first; responses expose
 * the headers the client reads (`ETag` for optimistic locking, `Location` after a create).
 */
@Configuration
class CorsConfig(private val properties: CatalogueProperties) : WebMvcConfigurer {

    override fun addCorsMappings(registry: CorsRegistry) {
        val cors = properties.cors
        if (cors.allowedOriginPatterns.isEmpty()) return

        registry.addMapping("/**")
            .allowedOriginPatterns(*cors.allowedOriginPatterns.toTypedArray())
            .allowedMethods("GET", "POST", "PUT", "DELETE", "OPTIONS")
            .allowedHeaders(
                HttpHeaders.ACCEPT,
                HttpHeaders.CONTENT_TYPE,
                HttpHeaders.AUTHORIZATION,
                HttpHeaders.IF_MATCH,
                HttpHeaders.IF_NONE_MATCH,
                "X-API-Version",
                "Idempotency-Key",
                "X-Request-Id"
            )
            .exposedHeaders(
                HttpHeaders.ETAG,
                HttpHeaders.LOCATION,
                HttpHeaders.RETRY_AFTER,
                "X-Request-Id"
            )
            // Bearer tokens travel in the Authorization header, not in cookies
            .allowCredentials(false)
            .maxAge(cors.maxAge.seconds)
    }
}
