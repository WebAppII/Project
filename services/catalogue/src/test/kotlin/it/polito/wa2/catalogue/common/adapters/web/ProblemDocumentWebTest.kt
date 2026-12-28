package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.application.ForbiddenOperationException
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.ResourceConflictException
import it.polito.wa2.catalogue.common.domain.ResourceNotFoundException
import it.polito.wa2.catalogue.events.domain.EventNotPublishedException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.events.domain.InvalidEventStateTransitionException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.idempotency.application.MissingOrInvalidIdempotencyKeyException
import it.polito.wa2.catalogue.sessions.domain.InvalidSessionStateTransitionException
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import org.hamcrest.Matchers.allOf
import org.hamcrest.Matchers.containsString
import org.hamcrest.Matchers.not
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.Arguments
import org.junit.jupiter.params.provider.MethodSource
import org.mockito.kotlin.any
import org.mockito.kotlin.anyOrNull
import org.mockito.kotlin.whenever
import org.springframework.http.HttpHeaders
import org.springframework.http.MediaType
import org.springframework.test.web.servlet.get
import org.springframework.test.web.servlet.post
import org.springframework.test.web.servlet.put
import com.jayway.jsonpath.JsonPath
import org.springframework.test.web.servlet.MockHttpServletRequestDsl
import java.sql.SQLTransientConnectionException
import org.springframework.dao.QueryTimeoutException
import java.sql.SQLException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull

/**
 * Verifies RFC 9457 responses with MockMvc (L13).
 * Covers failures from use cases, Spring MVC, and servlet filters.
 */
class ProblemDocumentWebTest : WebSliceTest() {
    // ---------------------------------------------------------------- failures of the use cases

    @ParameterizedTest(name = "{0} -> {1} {2}")
    @MethodSource("useCaseFailures")
    fun `a failure of the use case becomes its problem document`(
        failure: RuntimeException,
        status: Int,
        code: String,
    ) {
        // Arrange
        whenever(eventCommands.createEvent(any(), anyOrNull(), any())).thenThrow(failure)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                requestId("req-use-case")
                jsonBody("""{"title": "Film", "description": "Description"}""")
            }

            // Assert
            .andExpect {
                status { isEqualTo(status) }
                content { contentType(MediaType.APPLICATION_PROBLEM_JSON) }
                jsonPath("$.status") { value(status) }
                jsonPath("$.code") { value(code) }
                jsonPath("$.type") { value("https://api.example.com/problems/${code.replace('_', '-')}") }
                jsonPath("$.instance") { value("/events") }
                jsonPath("$.requestId") { value("req-use-case") }
            }
    }

    @Test
    fun `an unexpected failure answers 500 without revealing its message`() {
        // Arrange
        whenever(eventCommands.createEvent(any(), anyOrNull(), any()))
            .thenThrow(IllegalStateException("connection to db-password-42 refused"))

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                requestId("req-500")
                jsonBody("""{"title": "Film", "description": "Description"}""")
            }

            // Assert
            .andExpect {
                status { isInternalServerError() }
                jsonPath("$.code") { value("internal_error") }
                jsonPath("$.detail") { value("An unexpected internal error occurred") }
                // The class and the correlation id are all the client gets: the id finds the ERROR record (L13)
                jsonPath("$.requestId") { value("req-500") }
                content { string(not(containsString("db-password-42"))) }
                // A defect is not retryable, so no recovery estimate is given (L13)
                header { doesNotExist(HttpHeaders.RETRY_AFTER) }
            }
    }

    @Test
    fun `a wrapped transient database connection failure answers 503 with Retry-After`() {
        // Arrange
        whenever(eventCommands.createEvent(any(), anyOrNull(), any()))
            .thenThrow(
                IllegalStateException(
                    "Could not start transaction",
                    SQLTransientConnectionException("pool exhausted"),
                ),
            )

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "Description"}""")
            }

            // Assert
            .andExpect {
                status { isServiceUnavailable() }
                jsonPath("$.code") { value("database_unavailable") }
                jsonPath("$.detail") { value("A database connection is temporarily unavailable") }
                // The failure is transient: the client is told when a retry may succeed (L11, L13)
                header { string(HttpHeaders.RETRY_AFTER, "5") }
            }
    }

    @Test
    fun `a statement cancelled by the database timeout answers 503 with Retry-After`() {
        // Arrange
        whenever(eventCommands.createEvent(any(), anyOrNull(), any()))
            .thenThrow(
                QueryTimeoutException(
                    "could not execute statement",
                    SQLException("ERROR: canceling statement due to statement timeout", "57014"),
                ),
            )

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "Description"}""")
            }

            // Assert
            .andExpect {
                status { isServiceUnavailable() }
                jsonPath("$.code") { value("database_timeout") }
                jsonPath("$.detail") { value("A database statement took longer than its budget") }
                header { string(HttpHeaders.RETRY_AFTER, "5") }
            }
    }

    // ---------------------------------------------------------------- failures detected by Spring MVC

    @Test
    fun `a body that is not valid JSON is a malformed request`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film",""")
            }

            // Assert
            .andExpect {
                status { isBadRequest() }
                content { contentType(MediaType.APPLICATION_PROBLEM_JSON) }
                jsonPath("$.code") { value("malformed_request") }
            }
    }

    @Test
    fun `a body with an unknown property is a malformed request`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "D", "price": 10}""")
            }

            // Assert
            .andExpect {
                status { isBadRequest() }
                jsonPath("$.code") { value("malformed_request") }
            }
    }

    @Test
    fun `a numeric event title is a malformed request`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": 42, "description": "D"}""")
            }

            // Assert
            .andExpect {
                status { isBadRequest() }
                jsonPath("$.code") { value("malformed_request") }
            }
    }

    @Test
    fun `a body in another media type answers 415`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                contentType = MediaType.TEXT_PLAIN
                content = "title=Film"
            }

            // Assert
            .andExpect {
                status { isUnsupportedMediaType() }
                jsonPath("$.code") { value("unsupported_media_type") }
            }
    }

    @Test
    fun `an unsupported method answers 405 with the allowed methods`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/events") { asOrganiser() }

            // Assert
            .andExpect {
            status { isMethodNotAllowed() }
            header { string(HttpHeaders.ALLOW, allOf(containsString("GET"), containsString("POST"))) }
            jsonPath("$.code") { value("method_not_allowed") }
        }
    }

    @Test
    fun `an unknown route answers 404`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/no-such-resource") { asOrganiser() }

            // Assert
            .andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("not_found") }
        }
    }

    @Test
    fun `a blank identifier in the path is an invalid parameter`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/sessions/{sessionId}", " ")

            // Assert
            .andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("invalid_parameter") }
        }
    }

    // ---------------------------------------------------------------- answered by the servlet filters

    @Test
    fun `a body larger than the configured limit answers 413 before reaching the controller`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "${"x".repeat(1024 * 1024)}", "description": "D"}""")
            }

            // Assert
            .andExpect {
                status { isPayloadTooLarge() }
                jsonPath("$.code") { value("content_too_large") }
            }
    }

    @Test
    fun `a safe request id is echoed back on the response`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/no-such-resource") {
            asOrganiser()
            requestId("req-42")
        }

            // Assert
            .andExpect {
            header { string("X-Request-Id", "req-42") }
        }
    }

    // ---------------------------------------------------------------- correlation id in the problem document

    @Test
    fun `a failure detected by Spring MVC carries the request id`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                requestId("req-malformed")
                jsonBody("""{"title": "Film",""")
            }

            // Assert
            .andExpect {
                status { isBadRequest() }
                jsonPath("$.requestId") { value("req-malformed") }
            }
        mvc.get("/no-such-resource") {
            asOrganiser()
            requestId("req-unknown-route")
        }.andExpect {
            status { isNotFound() }
            jsonPath("$.requestId") { value("req-unknown-route") }
        }
    }

    @Test
    fun `an invalid request body carries the request id next to its field errors`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                requestId("req-invalid-body")
                jsonBody("""{"title": "", "description": "D"}""")
            }

            // Assert
            .andExpect {
                status { isUnprocessableEntity() }
                jsonPath("$.errors[0].field") { value("title") }
                jsonPath("$.requestId") { value("req-invalid-body") }
            }
    }

    @Test
    fun `a request refused by the security chain carries the request id`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/events") { requestId("req-anonymous") }

            // Assert
            .andExpect {
            status { isUnauthorized() }
            jsonPath("$.requestId") { value("req-anonymous") }
        }
        mvc.post("/events") { bearer("not-a-valid-token"); requestId("req-bad-token") }.andExpect {
            status { isUnauthorized() }
            jsonPath("$.requestId") { value("req-bad-token") }
        }
        mvc
            .post("/events") {
                bearer(CUSTOMER_TOKEN)
                requestId("req-customer")
                jsonBody("{}")
            }.andExpect {
                status { isForbidden() }
                jsonPath("$.requestId") { value("req-customer") }
            }
    }

    @Test
    fun `a body refused by the size limit carries the request id`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                requestId("req-too-large")
                jsonBody("""{"title": "${"x".repeat(1024 * 1024)}", "description": "D"}""")
            }

            // Assert
            .andExpect {
                status { isPayloadTooLarge() }
                jsonPath("$.requestId") { value("req-too-large") }
            }
    }

    @Test
    fun `without a request id from the client the problem carries the generated one`() {
        // Arrange
        val response = mvc.get("/no-such-resource").andReturn().response

        // Act
        val generated = assertNotNull(response.getHeader("X-Request-Id"))

        // Assert
        assertEquals(generated, JsonPath.read<String>(response.contentAsString, "$.requestId"))
    }

    @Test
    fun `an unsafe request id is replaced in the problem as in the header`() {
        // Arrange
        val response = mvc.get("/no-such-resource") {
            asOrganiser()
            requestId("bad id;")
        }.andReturn().response

        // Act
        val generated = assertNotNull(response.getHeader("X-Request-Id"))

        // Assert
        assertNotEquals("bad id;", generated)
        assertEquals(generated, JsonPath.read<String>(response.contentAsString, "$.requestId"))
    }

    private fun MockHttpServletRequestDsl.requestId(id: String) = header(CorrelationIdFilter.REQUEST_ID_HEADER, id)

    companion object {
        @JvmStatic
        fun useCaseFailures(): List<Arguments> =
            listOf(
                Arguments.of(ResourceNotFoundException("Seating plan", "p-1"), 404, "seating_plan_not_found"),
                Arguments.of(MissingOrInvalidIdempotencyKeyException("missing key"), 400, "invalid_idempotency_key"),
                Arguments.of(DomainValidationException("sales window is empty"), 422, "validation_failed"),
                Arguments.of(IdempotencyKeyReusedException("key"), 422, "idempotency_key_reused"),
                Arguments.of(ForbiddenOperationException("not the owner"), 403, "forbidden"),
                Arguments.of(
                    InvalidSessionStateTransitionException(SessionId("s1"), SessionStatus.DRAFT, SessionStatus.READY),
                    409,
                    "invalid_state_transition",
                ),
                Arguments.of(
                    InvalidEventStateTransitionException(EventId("e1"), EventPublicationState.ARCHIVED, EventPublicationState.PUBLISHED),
                    409,
                    "invalid_state_transition",
                ),
                Arguments.of(ResourceConflictException("concurrent plan"), 409, "conflict"),
                Arguments.of(EventNotPublishedException(EventId("e1"), EventPublicationState.DRAFT), 409, "event_not_published"),
                Arguments.of(IdempotencyKeyInProgressException("key"), 409, "idempotency_key_in_progress"),
                Arguments.of(ConcurrentModificationException("stale"), 412, "precondition_failed"),
            )
    }
}
