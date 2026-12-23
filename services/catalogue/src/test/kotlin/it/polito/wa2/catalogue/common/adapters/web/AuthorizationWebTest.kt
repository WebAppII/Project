package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.contract.Contracts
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
import org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get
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
 *
 * Every route, reads included, is also checked against the `security` the contract declares: only the
 * operations it marks public may be reached without a token (L24 deny by default). The security chain opens
 * only the public reads it lists, so a read added later is protected until both the contract and the chain
 * declare it public.
 */
class AuthorizationWebTest : WebSliceTest() {

    @Autowired
    @Qualifier("requestMappingHandlerMapping")
    private lateinit var handlerMapping: RequestMappingHandlerMapping

    @Test
    fun `the route table contains the write endpoints of the contract`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = writeRoutes().map { (method, pattern) -> "$method $pattern" }.toSet()

        // Assert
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
            actualValue
        )
    }

    @TestFactory
    fun `every write route refuses an anonymous caller with 401`(): List<DynamicTest> =
        writeRoutes().map { (method, pattern) ->
            dynamicTest("$method $pattern") {
                // Arrange (inline inputs or shared fixtures)

                // Act
                mvc.perform(request(method.asHttpMethod(), concrete(pattern)).contentType(MediaType.APPLICATION_JSON).content("{}"))

                    // Assert
                    .andExpect(status().isUnauthorized)
                    .andExpect(header().string(HttpHeaders.WWW_AUTHENTICATE, startsWith("Bearer")))
                    .andExpect(jsonPath("$.code").value("unauthorized"))
            }
        }

    @TestFactory
    fun `every write route refuses an invalid token with 401`(): List<DynamicTest> =
        writeRoutes().map { (method, pattern) ->
            dynamicTest("$method $pattern") {
                // Arrange (inline inputs or shared fixtures)

                // Act
                mvc.perform(
                    request(method.asHttpMethod(), concrete(pattern))
                        .header(HttpHeaders.AUTHORIZATION, "Bearer not-a-valid-token")
                        .contentType(MediaType.APPLICATION_JSON)
                        .content("{}")
                )

                    // Assert
                    .andExpect(status().isUnauthorized)
                    .andExpect(jsonPath("$.code").value("unauthorized"))
            }
        }

    @TestFactory
    fun `every write route refuses a customer with 403`(): List<DynamicTest> =
        writeRoutes().map { (method, pattern) ->
            dynamicTest("$method $pattern") {
                // Arrange (inline inputs or shared fixtures)

                // Act
                mvc.perform(
                    request(method.asHttpMethod(), concrete(pattern))
                        .header(HttpHeaders.AUTHORIZATION, "Bearer $CUSTOMER_TOKEN")
                        .contentType(MediaType.APPLICATION_JSON)
                        .content("{}")
                )

                    // Assert
                    .andExpect(status().isForbidden)
                    .andExpect(jsonPath("$.code").value("forbidden"))
                verifyNoInteractions(eventCommands, venueCommands, seatingPlanCommands, sessionCommands, sessionPublications)
            }
        }

    @TestFactory
    fun `only the operations the contract declares public are reachable without a token`(): List<DynamicTest> {
        val public = Contracts.catalogue.anonymousOperations.map(::normalised).toSet()
        return allRoutes().map { (method, pattern) ->
            val isPublic = normalised("$method $pattern") in public
            dynamicTest("$method $pattern is ${if (isPublic) "public" else "protected"}") {
                // Arrange (inline inputs or shared fixtures)

                // The central version strategy rejects an unsupported X-API-Version before any handler: a 400 once
                // the security chain has let the anonymous request through, and the chain itself answers 401

                // Act
                mvc.perform(
                    request(method.asHttpMethod(), concrete(pattern))
                        .header("X-API-Version", "0.9")
                        .contentType(MediaType.APPLICATION_JSON)
                        .content("{}")
                )

                    // Assert
                    .andExpect(status().`is`(if (isPublic) 400 else 401))
            }
        }
    }

    @TestFactory
    fun `every public operation verifies a token that is sent and documents its 401`(): List<DynamicTest> {
        val public = Contracts.catalogue.anonymousOperations.map(::normalised).toSet()
        return allRoutes()
            .filter { (method, pattern) -> normalised("$method $pattern") in public }
            .map { (method, pattern) ->
                dynamicTest("$method $pattern") {
                    // Arrange (inline inputs or shared fixtures)

                    // Act
                    mvc.perform(
                        request(method.asHttpMethod(), concrete(pattern))
                            .header(HttpHeaders.AUTHORIZATION, "Bearer not-a-valid-token")
                    )

                        // Assert
                        .andExpect(status().isUnauthorized)
                        .andExpect(jsonPath("$.code").value("unauthorized"))
                }
            }
    }

    @Test
    fun `a GET outside the public reads needs a token`() {
        // Arrange (inline inputs or shared fixtures)

        // Deny by default: neither the operational endpoints nor an unknown path are open to anonymous callers

        for (path in listOf("/actuator/metrics", "/actuator/env", "/no-such-resource", "/events/x/y")) {

            // Act
            mvc.perform(get(path))

                // Assert
                .andExpect(status().isUnauthorized)
                .andExpect(jsonPath("$.code").value("unauthorized"))
        }
    }

    @Test
    fun `every public operation of the contract documents 401 explicitly`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val undocumented =
            Contracts.catalogue.anonymousOperations.filterNot { "401" in Contracts.catalogue.documentedStatuses(it) }

        // Assert
        assertEquals(emptyList(), undocumented)
    }

    @Test
    fun `the public operations of the contract are all reads`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val publicWrites = Contracts.catalogue.anonymousOperations.filterNot { it.startsWith("GET ") }

        // Assert
        assertEquals(emptyList(), publicWrites)
    }

    /** Every route handled by our controllers, as (method, path pattern). */
    private fun allRoutes(): List<Pair<RequestMethod, String>> =
        handlerMapping.handlerMethods
            .filterValues { it.beanType.packageName.startsWith("it.polito.wa2.catalogue") }
            .keys
            .flatMap { mapping ->
                val patterns = mapping.pathPatternsCondition?.patternValues.orEmpty()
                mapping.methodsCondition.methods.flatMap { method -> patterns.map { method to it } }
            }

    /** Path variables are compared by position, not by name. */
    private fun normalised(operation: String) = operation.replace(Regex("\\{[^}]+}"), "{}")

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
