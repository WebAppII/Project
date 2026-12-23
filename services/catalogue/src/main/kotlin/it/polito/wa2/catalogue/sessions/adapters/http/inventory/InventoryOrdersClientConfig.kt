package it.polito.wa2.catalogue.sessions.adapters.http.inventory

import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.sessions.adapters.http.inventory.generated.api.InternalApi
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
            val correlationId =
                checkNotNull(MDC.get(REQUEST_ID_MDC_KEY)) {
                    "No correlation ID is available for the Inventory & Orders request"
                }
            request.headers.set(REQUEST_ID_HEADER, correlationId)

            val response = execution.execute(request, body)
            if (response.headers.getFirst(REQUEST_ID_HEADER) != correlationId) {
                response.close()
                error("Inventory & Orders returned a different X-Request-Id than the originating request")
            }
            response
        }

    private companion object {
        const val API_VERSION_HEADER = "X-API-Version"
        const val API_VERSION = "1.0"
        const val REQUEST_ID_HEADER = "X-Request-Id"
        const val REQUEST_ID_MDC_KEY = "requestId"
    }
}
