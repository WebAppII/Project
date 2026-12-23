package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.Keycloak
import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.config.JacksonConfig
import it.polito.wa2.catalogue.contract.Contracts
import it.polito.wa2.catalogue.events.application.EventCommandService
import it.polito.wa2.catalogue.events.application.EventQueryService
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.seatingplans.application.SeatingPlanCommandService
import it.polito.wa2.catalogue.seatingplans.application.SeatingPlanQueryService
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.application.SessionCommandService
import it.polito.wa2.catalogue.sessions.application.SessionPublicationService
import it.polito.wa2.catalogue.sessions.application.SessionQueryService
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.venues.application.VenueCommandService
import it.polito.wa2.catalogue.venues.application.VenueQueryService
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.boot.context.properties.EnableConfigurationProperties
import org.springframework.boot.test.context.TestConfiguration
import org.springframework.boot.webmvc.test.autoconfigure.MockMvcBuilderCustomizer
import org.springframework.boot.webmvc.test.autoconfigure.WebMvcTest
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Import
import org.springframework.context.annotation.Primary
import org.springframework.http.HttpHeaders
import org.springframework.http.MediaType
import org.springframework.security.config.annotation.web.configuration.EnableWebSecurity
import org.springframework.security.oauth2.client.OAuth2AuthorizedClientService
import org.springframework.security.oauth2.client.registration.ClientRegistrationRepository
import org.springframework.security.oauth2.jwt.BadJwtException
import org.springframework.security.oauth2.jwt.Jwt
import org.springframework.security.oauth2.jwt.JwtDecoder
import org.springframework.test.context.bean.override.mockito.MockitoBean
import org.springframework.test.web.servlet.MockHttpServletRequestDsl
import org.springframework.test.web.servlet.MockMvc
import java.time.Instant
import java.time.OffsetDateTime

/**
 * Base of the HTTP-layer tests (L21 Part 03): a `@WebMvcTest` slice with the controllers, the
 * `ProblemDetailsHandler`, the servlet filters and the real security chain of [Keycloak], driven through
 * MockMvc with no socket and no database. Routing, binding, Bean Validation, headers and problem documents
 * are therefore checked exactly as Spring MVC applies them.
 *
 * - The application services are stubbed here and tested separately with unit and PostgreSQL integration tests.
 * - Only the token decoding is replaced: [TestTokens] turns a few fixed bearer values into JWTs, which then
 *   go through the real role converter and authorization rules.
 * - Every subclass shares this configuration, so Spring builds the slice once.
 */
@WebMvcTest
@Import(Keycloak::class, ProblemResponseWriter::class, WebSliceTest.TestTokens::class, JacksonConfig::class)
abstract class WebSliceTest {
    @Autowired
    protected lateinit var mvc: MockMvc

    @MockitoBean
    protected lateinit var eventQueries: EventQueryService

    @MockitoBean
    protected lateinit var eventCommands: EventCommandService

    @MockitoBean
    protected lateinit var venueQueries: VenueQueryService

    @MockitoBean
    protected lateinit var venueCommands: VenueCommandService

    @MockitoBean
    protected lateinit var seatingPlanQueries: SeatingPlanQueryService

    @MockitoBean
    protected lateinit var seatingPlanCommands: SeatingPlanCommandService

    @MockitoBean
    protected lateinit var sessionQueries: SessionQueryService

    @MockitoBean
    protected lateinit var sessionCommands: SessionCommandService

    @MockitoBean
    protected lateinit var sessionPublications: SessionPublicationService

    /** Needed by the client-credentials manager of [Keycloak], which these tests never use. */
    @MockitoBean
    private lateinit var clientRegistrations: ClientRegistrationRepository

    @MockitoBean
    private lateinit var authorizedClients: OAuth2AuthorizedClientService

    // ---------------------------------------------------------------- request helpers

    protected fun MockHttpServletRequestDsl.asOrganiser() = header(HttpHeaders.AUTHORIZATION, "Bearer $ORGANISER_TOKEN")

    protected fun MockHttpServletRequestDsl.bearer(token: String) = header(HttpHeaders.AUTHORIZATION, "Bearer $token")

    protected fun MockHttpServletRequestDsl.idempotencyKey() = header("Idempotency-Key", IDEMPOTENCY_KEY)

    protected fun MockHttpServletRequestDsl.jsonBody(json: String) {
        contentType = MediaType.APPLICATION_JSON
        content = json
    }

    // ---------------------------------------------------------------- tokens

    /**
     * In Spring Boot 4 the security auto-configuration lives in its own module and is not part of the
     * `@WebMvcTest` slice: `@EnableWebSecurity` provides `HttpSecurity`, so the chain of [Keycloak] is built as in production.
     */
    @TestConfiguration
    @EnableWebSecurity
    @EnableConfigurationProperties(CatalogueProperties::class)
    class TestTokens {
        /**
         * Every response of every test in the slice is checked against `docs/openapi/catalogue-api.yaml`,
         * and so is every request body the service accepts (L22 slide 61): a drift between the controllers
         * and the committed document fails the test that shows it.
         */
        @Bean
        fun openApiContractCheck() =
            MockMvcBuilderCustomizer { builder ->
                builder.alwaysDo { result ->
                    val request = result.request
                    val response = result.response
                    Contracts.catalogue.verifyResponse(
                        request.method.orEmpty(),
                        request.requestURI.orEmpty(),
                        response.status,
                        response.contentType,
                        { response.getHeader(it) },
                        response.contentAsByteArray.toString(Charsets.UTF_8),
                    )
                    if (response.status in 200..299) {
                        Contracts.catalogue.verifyRequestBody(
                            request.method.orEmpty(),
                            request.requestURI.orEmpty(),
                            request.contentType,
                            request.contentAsByteArray?.toString(Charsets.UTF_8).orEmpty(),
                        )
                    }
                }
            }

        @Bean
        @Primary
        fun testJwtDecoder(): JwtDecoder =
            JwtDecoder { token ->
                val (subject, role) = TOKENS[token] ?: throw BadJwtException("invalid test bearer")
                Jwt
                    .withTokenValue(token)
                    .header("alg", "none")
                    .subject(subject)
                    .claim("realm_access", mapOf("roles" to listOf(role)))
                    .build()
            }
    }

    companion object {
        const val ORGANISER_TOKEN = "organiser-token"
        const val ADMIN_TOKEN = "admin-token"
        const val CUSTOMER_TOKEN = "customer-token"
        const val IDEMPOTENCY_KEY = "11111111-1111-4111-8111-111111111111"

        private val TOKENS =
            mapOf(
                ORGANISER_TOKEN to ("organiser-1" to "ORGANIZER"),
                ADMIN_TOKEN to ("admin-1" to "ADMIN"),
                CUSTOMER_TOKEN to ("customer-1" to "CUSTOMER"),
            )

        /** The caller the controllers must derive from [ORGANISER_TOKEN]. */
        val ORGANISER = Caller("organiser-1", false)

        // ------------------------------------------------------------ domain objects returned by the stubs

        private val organiserId = OrganiserId("organiser-1")
        val SEAT = PlanSeat(SeatId("seat-1"), "Main", "A", "1")
        val VENUE = Venue.create(VenueId("venue-1"), organiserId, VenueDetails("Hall", "Turin", "Europe/Rome"))
        val PLAN = SeatingPlan.create(PlanId("plan-1"), VENUE.venueId, 1, "Main", listOf(SEAT))
        val EVENT = Event(EventId("evt-1"), organiserId, EventDetails("Film", "Description", EventPublicationState.PUBLISHED), version = 1)
        val CONFIGURATION =
            SessionConfiguration(
                venueId = VENUE.venueId,
                planId = PLAN.planId,
                startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
                endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
                salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
                salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
                priceTiers = listOf(PriceTier(PriceTierId("tier-1"), "Standard", Money.parseEur("12.00"))),
                seatPrices = listOf(SeatPrice(SEAT.seatId, PriceTierId("tier-1"))),
            )
        val SESSION: Session = Session.createDraft(SessionId("ses-1"), EVENT.eventId, organiserId, CONFIGURATION, VENUE, PLAN)

        /** The JSON body that [CONFIGURATION] is parsed from. */
        val SESSION_REQUEST =
            """
            {
              "venueId": "venue-1",
              "planId": "plan-1",
              "startsAt": "2027-07-10T21:00:00+02:00",
              "endsAt": "2027-07-10T23:00:00+02:00",
              "salesOpenAt": "2026-01-01T10:00:00Z",
              "salesCloseAt": "2027-07-10T19:00:00Z",
              "priceTiers": [{"priceTierId": "tier-1", "name": "Standard", "price": {"amount": "12.00", "currency": "EUR"}}],
              "seatPrices": [{"seatId": "seat-1", "priceTierId": "tier-1"}]
            }
            """.trimIndent()
    }
}
