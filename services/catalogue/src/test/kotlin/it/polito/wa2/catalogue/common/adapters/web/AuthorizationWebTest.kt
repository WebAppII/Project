package it.polito.wa2.catalogue.common.adapters.web

import kotlin.test.Test
import kotlin.test.assertEquals
import org.hamcrest.Matchers.startsWith
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.DynamicTest.dynamicTest
import org.junit.jupiter.api.TestFactory
import org.mockito.Mockito.verifyNoInteractions
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.beans.factory.annotation.Qualifier
import org.springframework.http.HttpHeaders
import org.springframework.http.MediaType
import org.springframework.test.web.servlet.request.MockMvcRequestBuilders.request
import org.springframework.test.web.servlet.result.MockMvcResultMatchers.header
import org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath
import org.springframework.test.web.servlet.result.MockMvcResultMatchers.status
import org.springframework.web.bind.annotation.RequestMethod
import org.springframework.web.servlet.mvc.method.annotation.RequestMappingHandlerMapping

/**
 * Authorization of every write route (L22 slide 63): an anonymous, an invalid-token and a wrong-role case
 * for each one. The routes are read from the handler mapping of Spring MVC, not listed by hand, so a new
 * endpoint is covered as soon as it exists.
 */
class AuthorizationWebTest : WebSliceTest() {

    @Autowired
    @Qualifier("requestMappingHandlerMapping")
    private lateinit var handlerMapping: RequestMappingHandlerMapping

    @Test
    fun `the route table contains the write endpoints of the contract`() {
        assertEquals(
            setOf(
                "POST /events",
                "POST /venues",
                "POST /venues/{venueId}/seating-plans",
                "POST /events/{eventId}/sessions",
                "POST /sessions/{sessionId}/publication",
                "PUT /venues/{venueId}",
                "PUT /events/{eventId}",
                "PUT /sessions/{sessionId}"
            ),
            writeRoutes().map { (method, pattern) -> "$method $pattern" }.toSet()
        )
    }

    @TestFactory
    fun `every write route refuses an anonymous caller with 401`(): List<DynamicTest> =
        writeRoutes().map { (method, pattern) ->
            dynamicTest("$method $pattern") {
                mvc.perform(request(method.asHttpMethod(), concrete(pattern)).contentType(MediaType.APPLICATION_JSON).content("{}"))
                    .andExpect(status().isUnauthorized)
                    .andExpect(header().string(HttpHeaders.WWW_AUTHENTICATE, startsWith("Bearer")))
                    .andExpect(jsonPath("$.code").value("unauthorized"))
            }
        }

    @TestFactory
    fun `every write route refuses an invalid token with 401`(): List<DynamicTest> =
        writeRoutes().map { (method, pattern) ->
            dynamicTest("$method $pattern") {
                mvc.perform(
                    request(method.asHttpMethod(), concrete(pattern))
                        .header(HttpHeaders.AUTHORIZATION, "Bearer not-a-valid-token")
                        .contentType(MediaType.APPLICATION_JSON)
                        .content("{}")
                )
                    .andExpect(status().isUnauthorized)
                    .andExpect(jsonPath("$.code").value("unauthorized"))
            }
        }

    @TestFactory
    fun `every write route refuses a customer with 403`(): List<DynamicTest> =
        writeRoutes().map { (method, pattern) ->
            dynamicTest("$method $pattern") {
                mvc.perform(
                    request(method.asHttpMethod(), concrete(pattern))
                        .header(HttpHeaders.AUTHORIZATION, "Bearer $CUSTOMER_TOKEN")
                        .contentType(MediaType.APPLICATION_JSON)
                        .content("{}")
                )
                    .andExpect(status().isForbidden)
                    .andExpect(jsonPath("$.code").value("forbidden"))
                verifyNoInteractions(eventCommands, venueCommands, seatingPlanCommands, sessionCommands, sessionPublications)
            }
        }

    /** Every non-GET route handled by our controllers, as (method, path pattern). */
    private fun writeRoutes(): List<Pair<RequestMethod, String>> =
        handlerMapping.handlerMethods.keys
            .flatMap { mapping ->
                val patterns = mapping.pathPatternsCondition?.patternValues.orEmpty()
                mapping.methodsCondition.methods
                    .filter { it != RequestMethod.GET }
                    .flatMap { method -> patterns.map { method to it } }
            }

    /** A concrete URI for [pattern], with every path variable filled in. */
    private fun concrete(pattern: String) = pattern.replace(Regex("\\{[^}]+}"), "x")
}
