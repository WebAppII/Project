package it.polito.wa2.catalogue.adapters.inbound.web

import it.polito.wa2.catalogue.contract.Contracts
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.beans.factory.annotation.Qualifier
import org.springframework.web.servlet.mvc.method.annotation.RequestMappingHandlerMapping

/**
 * The route table of Spring MVC against `docs/openapi/catalogue-api.yaml` (L14 Part 03).
 *
 * The document describes the whole Catalogue API the team is building (option A), so it may list operations
 * that do not exist yet; they are named in [NOT_YET_IMPLEMENTED]. The list can only shrink: implementing an
 * operation makes the second test fail until it is removed from the list, and an endpoint that the document
 * does not describe makes the first test fail until the document is updated.
 */
class OperationsContractWebTest : WebSliceTest() {

    @Autowired
    @Qualifier("requestMappingHandlerMapping")
    private lateinit var handlerMapping: RequestMappingHandlerMapping

    @Test
    fun `every implemented operation is described in the OpenAPI document`() {
        val undocumented = implementedOperations() - Contracts.catalogue.operations.map(::normalised).toSet()

        assertTrue(undocumented.isEmpty(), "Implemented but not in catalogue-api.yaml: $undocumented")
    }

    @Test
    fun `the documented operations not implemented yet are exactly the known ones`() {
        val notImplemented = Contracts.catalogue.operations.map(::normalised).toSet() - implementedOperations()

        assertEquals(NOT_YET_IMPLEMENTED.map(::normalised).toSet(), notImplemented)
    }

    /** Every operation handled by our controllers, as `METHOD /path/{}`. */
    private fun implementedOperations(): Set<String> =
        handlerMapping.handlerMethods
            .filterValues { it.beanType.packageName.startsWith("it.polito.wa2.catalogue") }
            .keys
            .flatMap { mapping ->
                val patterns = mapping.pathPatternsCondition?.patternValues.orEmpty()
                mapping.methodsCondition.methods.flatMap { method -> patterns.map { normalised("$method $it") } }
            }
            .toSet()

    /** Path variables are compared by position, not by name. */
    private fun normalised(operation: String) = operation.replace(Regex("\\{[^}]+}"), "{}")

    private companion object {
        /** Described in the document and still to be built: remove an entry when its endpoint exists. */
        val NOT_YET_IMPLEMENTED = setOf(
            "GET /venues",
            "GET /venues/{venueId}",
            "PUT /venues/{venueId}",
            "GET /venues/{venueId}/seating-plans",
            "GET /seating-plans/{planId}",
            "GET /events",
            "GET /events/{eventId}",
            "PUT /events/{eventId}",
            "GET /events/{eventId}/sessions",
            "PUT /sessions/{sessionId}"
        )
    }
}
