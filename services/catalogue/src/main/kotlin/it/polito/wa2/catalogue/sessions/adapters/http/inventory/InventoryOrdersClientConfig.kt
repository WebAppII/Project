package it.polito.wa2.catalogue.sessions.adapters.http.inventory

import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.api.InternalApi
import java.io.IOException
import kotlin.time.TimeSource
import org.slf4j.LoggerFactory
import org.slf4j.MDC
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Configuration
import org.springframework.http.HttpHeaders
import org.springframework.http.client.ClientHttpRequestInterceptor
import org.springframework.http.client.JdkClientHttpRequestFactory
import org.springframework.security.oauth2.client.OAuth2AuthorizeRequest
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientManager
import org.springframework.web.client.RestClient
import org.springframework.web.client.support.RestClientAdapter
import org.springframework.web.service.invoker.HttpServiceProxyFactory
import java.net.http.HttpClient

/**
 * Configures the [InternalApi] client generated from the Inventory & Orders OpenAPI contract (L14).
 * Sets the base URL, connection and read timeouts, and API version header (L07, L11, L13).
 * Forwards the correlation ID from the MDC when present (L12).
 */
@Configuration
class InventoryOrdersClientConfig {
    @Bean
    fun inventoryOrdersApi(
        properties: CatalogueProperties,
        authorizedClientManager: OAuth2AuthorizedClientManager,
    ): InternalApi {
        val config = properties.inventoryOrders
        val requestFactory =
            JdkClientHttpRequestFactory(
                HttpClient.newBuilder().connectTimeout(config.connectTimeout).build(),
            ).apply { setReadTimeout(config.readTimeout) }

        val restClient =
            RestClient
                .builder()
                .baseUrl(config.baseUrl)
                .requestFactory(requestFactory)
                .defaultHeader(API_VERSION_HEADER, API_VERSION)
                .requestInterceptor(oauth2ClientCredentialsInterceptor(authorizedClientManager))
                .requestInterceptor(correlationIdInterceptor())
                // Last, so the duration covers the call to Inventory only, not obtaining the service token
                .requestInterceptor(callLoggingInterceptor())
                .build()

        return HttpServiceProxyFactory
            .builderFor(RestClientAdapter.create(restClient))
            .build()
            .createClient(InternalApi::class.java)
    }

    private fun oauth2ClientCredentialsInterceptor(authorizedClientManager: OAuth2AuthorizedClientManager) =
        ClientHttpRequestInterceptor { request, body, execution ->
            val authorizedClient =
                authorizedClientManager.authorize(
                    OAuth2AuthorizeRequest
                        .withClientRegistrationId("inventory-orders")
                        .principal("catalogue-service")
                        .build(),
                ) ?: error("Could not obtain an Inventory & Orders service token")

            request.headers.set(
                HttpHeaders.AUTHORIZATION,
                "Bearer ${authorizedClient.accessToken.tokenValue}",
            )
            execution.execute(request, body)
        }

    /** Copies the correlation id of the current request or task onto the outbound call. */
    private fun correlationIdInterceptor() =
        ClientHttpRequestInterceptor { request, body, execution ->
            MDC.get(REQUEST_ID_MDC_KEY)?.let { request.headers.set(REQUEST_ID_HEADER, it) }
            execution.execute(request, body)
        }

    /**
     * Logs every call to Inventory & Orders before and after it, with method, path, status and duration (L13):
     * a slow or failing dependency is then visible in the logs, under the correlation id of the call.
     * Headers and bodies are never logged: they carry the service token and the session configuration.
     */
    private fun callLoggingInterceptor() =
        ClientHttpRequestInterceptor { request, body, execution ->
            val call = "${request.method} ${request.uri.path}"
            log.info("Inventory & Orders call: {}", call)
            val started = TimeSource.Monotonic.markNow()
            val response =
                try {
                    execution.execute(request, body)
                } catch (ex: IOException) {
                    // Timeouts and network failures: no response at all
                    log.warn(
                        "Inventory & Orders call: {} failed after {} ms: {}",
                        call,
                        started.elapsedNow().inWholeMilliseconds,
                        ex.message ?: ex.javaClass.simpleName,
                    )
                    throw ex
                }
            log.info(
                "Inventory & Orders call: {} answered {} in {} ms",
                call,
                response.statusCode.value(),
                started.elapsedNow().inWholeMilliseconds,
            )
            response
        }

    private companion object {
        private val log = LoggerFactory.getLogger(InventoryOrdersClientConfig::class.java)

        const val API_VERSION_HEADER = "X-API-Version"
        const val API_VERSION = "1.0"
        const val REQUEST_ID_HEADER = "X-Request-Id"
        const val REQUEST_ID_MDC_KEY = "requestId"
    }
}
