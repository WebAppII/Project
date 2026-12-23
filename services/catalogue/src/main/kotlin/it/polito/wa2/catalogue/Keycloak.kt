package it.polito.wa2.catalogue

import it.polito.wa2.catalogue.common.adapters.web.ADMIN_ROLE
import it.polito.wa2.catalogue.common.adapters.web.ProblemResponseWriter
import it.polito.wa2.catalogue.common.adapters.web.ProblemTypes
import org.springframework.beans.factory.annotation.Value
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Configuration
import org.springframework.core.convert.converter.Converter
import org.springframework.http.HttpMethod
import org.springframework.security.config.annotation.web.builders.HttpSecurity
import org.springframework.security.config.http.SessionCreationPolicy
import org.springframework.security.core.GrantedAuthority
import org.springframework.security.core.authority.SimpleGrantedAuthority
import org.springframework.security.oauth2.client.AuthorizedClientServiceOAuth2AuthorizedClientManager
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientManager
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientProviderBuilder
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientService
import org.springframework.security.oauth2.client.registration.ClientRegistrationRepository
import org.springframework.security.oauth2.core.DelegatingOAuth2TokenValidator
import org.springframework.security.oauth2.core.OAuth2Error
import org.springframework.security.oauth2.core.OAuth2TokenValidator
import org.springframework.security.oauth2.core.OAuth2TokenValidatorResult
import org.springframework.security.oauth2.jwt.Jwt
import org.springframework.security.oauth2.jwt.JwtDecoder
import org.springframework.security.oauth2.jwt.JwtValidators
import org.springframework.security.oauth2.jwt.NimbusJwtDecoder
import org.springframework.security.oauth2.server.resource.authentication.JwtAuthenticationConverter
import org.springframework.security.oauth2.server.resource.web.BearerTokenAuthenticationEntryPoint
import org.springframework.security.oauth2.server.resource.web.access.BearerTokenAccessDeniedHandler
import org.springframework.security.web.SecurityFilterChain
import org.springframework.security.web.header.writers.ReferrerPolicyHeaderWriter

@Configuration
class Keycloak(
    @Value("\${keycloak.issuer-uri}") private val issuerUri: String,
    @Value("\${keycloak.jwk-set-uri}") private val jwkSetUri: String,
    @Value("\${keycloak.catalogue-audience}") private val catalogueAudience: String,
) {
    @Bean
    fun jwtDecoder(): JwtDecoder {
        val decoder = NimbusJwtDecoder.withJwkSetUri(jwkSetUri).build()
        decoder.setJwtValidator(
            DelegatingOAuth2TokenValidator(
                JwtValidators.createDefaultWithIssuer(issuerUri),
                AudienceValidator(catalogueAudience),
            ),
        )
        return decoder
    }

    @Bean
    fun jwtAuthenticationConverter(): JwtAuthenticationConverter {
        val converter = JwtAuthenticationConverter()
        converter.setJwtGrantedAuthoritiesConverter(
            Converter<Jwt, Collection<GrantedAuthority>> { jwt ->
                val realmAccess = jwt.claims["realm_access"] as? Map<*, *>
                val roles = realmAccess?.get("roles") as? Collection<*>
                roles.orEmpty()
                    .filterIsInstance<String>()
                    .map { role -> SimpleGrantedAuthority("ROLE_$role") }
            },
        )
        return converter
    }

    @Bean
    fun securityFilterChain(
        http: HttpSecurity,
        jwtAuthenticationConverter: JwtAuthenticationConverter,
        problems: ProblemResponseWriter,
    ): SecurityFilterChain {
        // The bearer handlers set the status and WWW-Authenticate header; the body is our RFC 9457 document (L13)
        val bearerEntryPoint = BearerTokenAuthenticationEntryPoint()
        val bearerAccessDenied = BearerTokenAccessDeniedHandler()
        http
            .csrf { it.disable() }
            // Applies CorsConfig to the security chain, so browser preflights are answered before authorization
            .cors { }
            .sessionManagement { it.sessionCreationPolicy(SessionCreationPolicy.STATELESS) }
            // Security headers on every response, written once here (L24). The defaults stay: nosniff,
            // X-Frame-Options DENY, no-store for responses that set no Cache-Control of their own.
            // The API serves only JSON, so a browser opening a response may load and run nothing, and may not
            // frame it; no URL of the API leaks in a Referer header.
            .headers { headers ->
                headers
                    .contentSecurityPolicy { it.policyDirectives(CONTENT_SECURITY_POLICY) }
                    .referrerPolicy { it.policy(ReferrerPolicyHeaderWriter.ReferrerPolicy.NO_REFERRER) }
            }
            // Deny by default (L24): only the probes and the reads the contract declares public are open to
            // anonymous callers; any other route, a read added later included, needs a valid token
            .authorizeHttpRequests { authorize ->
                authorize
                    .requestMatchers("/actuator/health", "/actuator/health/**").permitAll()
                    // Error dispatches of public reads must not turn into a 401
                    .requestMatchers("/error").permitAll()
                    .requestMatchers(HttpMethod.GET, *PUBLIC_READS).permitAll()
                    .requestMatchers(HttpMethod.POST, "/**").hasAnyRole(ORGANIZER_ROLE, ADMIN_ROLE)
                    .requestMatchers(HttpMethod.PUT, "/**").hasAnyRole(ORGANIZER_ROLE, ADMIN_ROLE)
                    .requestMatchers(HttpMethod.PATCH, "/**").hasAnyRole(ORGANIZER_ROLE, ADMIN_ROLE)
                    .requestMatchers(HttpMethod.DELETE, "/**").hasAnyRole(ORGANIZER_ROLE, ADMIN_ROLE)
                    .anyRequest().authenticated()
            }
            .exceptionHandling { handling ->
                handling.authenticationEntryPoint { request, response, ex ->
                    bearerEntryPoint.commence(request, response, ex)
                    problems.write(request, response, ProblemTypes.UNAUTHORIZED, "A valid bearer token is required")
                }
                handling.accessDeniedHandler { request, response, ex ->
                    bearerAccessDenied.handle(request, response, ex)
                    problems.write(request, response, ProblemTypes.FORBIDDEN, "The caller lacks the required role")
                }
            }
            .oauth2ResourceServer { resourceServer ->
                resourceServer.jwt { jwt ->
                    jwt.jwtAuthenticationConverter(jwtAuthenticationConverter)
                }
                // An invalid token on any request is answered with the same problem document
                resourceServer.authenticationEntryPoint { request, response, ex ->
                    bearerEntryPoint.commence(request, response, ex)
                    problems.write(request, response, ProblemTypes.UNAUTHORIZED, "The bearer token is invalid or expired")
                }
            }
        return http.build()
    }

    @Bean
    fun authorizedClientManager(
        registrations: ClientRegistrationRepository,
        authorizedClients: OAuth2AuthorizedClientService,
    ): OAuth2AuthorizedClientManager {
        val manager = AuthorizedClientServiceOAuth2AuthorizedClientManager(
            registrations,
            authorizedClients,
        )
        manager.setAuthorizedClientProvider(
            OAuth2AuthorizedClientProviderBuilder.builder()
                .clientCredentials()
                .build(),
        )
        return manager
    }
}

internal class AudienceValidator(private val requiredAudience: String) : OAuth2TokenValidator<Jwt> {
    override fun validate(token: Jwt): OAuth2TokenValidatorResult =
        if (token.audience?.contains(requiredAudience) == true) {
            OAuth2TokenValidatorResult.success()
        } else {
            OAuth2TokenValidatorResult.failure(
                OAuth2Error("invalid_token", "Required token audience is missing", null),
            )
        }
}

/** Realm role of the organisers, who manage their own venues, events and sessions. */
private const val ORGANIZER_ROLE = "ORGANIZER"

/**
 * Policy of a JSON API (L24, "The hardened resource server"): no source of any kind may be loaded or run, and no
 * page may embed a response in a frame (`frame-ancestors` is not covered by `default-src`).
 */
internal const val CONTENT_SECURITY_POLICY = "default-src 'none'; frame-ancestors 'none'"

/**
 * The read operations that `docs/openapi/catalogue-api.yaml` declares public (`security: []` or `[{}, ...]`).
 * `AuthorizationWebTest` checks this list against the contract, route by route.
 */
private val PUBLIC_READS = arrayOf(
    "/events",
    "/events/*",
    "/events/*/sessions",
    "/sessions/*",
    "/venues",
    "/venues/*",
    "/venues/*/seating-plans",
    "/seating-plans/*",
)
