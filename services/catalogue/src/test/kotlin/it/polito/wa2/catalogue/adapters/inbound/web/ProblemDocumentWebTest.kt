package it.polito.wa2.catalogue.adapters.inbound.web

import it.polito.wa2.catalogue.application.exceptions.ForbiddenOperationException
import it.polito.wa2.catalogue.application.exceptions.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.application.exceptions.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.application.exceptions.MissingOrInvalidIdempotencyKeyException
import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.common.DomainValidationException
import it.polito.wa2.catalogue.domain.common.ResourceConflictException
import it.polito.wa2.catalogue.domain.common.ResourceNotFoundException
import it.polito.wa2.catalogue.domain.events.EventNotPublishedException
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.events.InvalidEventStateTransitionException
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.InvalidSessionStateTransitionException
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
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
import java.sql.SQLTransientConnectionException
import kotlin.test.Test

/**
 * The single RFC 9457 format of every failure (L13), checked on real responses: what the use cases throw,
 * what Spring MVC rejects before a controller runs, and what the servlet filters answer by themselves.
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
        whenever(eventCommands.createEvent(any(), anyOrNull(), any())).thenThrow(failure)

        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "Description", "publicationState": "PUBLISHED"}""")
            }.andExpect {
                status { isEqualTo(status) }
                content { contentType(MediaType.APPLICATION_PROBLEM_JSON) }
                jsonPath("$.status") { value(status) }
                jsonPath("$.code") { value(code) }
                jsonPath("$.type") { value("https://api.example.com/problems/${code.replace('_', '-')}") }
                jsonPath("$.instance") { value("/events") }
            }
    }

    @Test
    fun `an unexpected failure answers 500 without revealing its message`() {
        whenever(eventCommands.createEvent(any(), anyOrNull(), any()))
            .thenThrow(IllegalStateException("connection to db-password-42 refused"))

        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "Description", "publicationState": "PUBLISHED"}""")
            }.andExpect {
                status { isInternalServerError() }
                jsonPath("$.code") { value("internal_error") }
                jsonPath("$.detail") { value("An unexpected internal error occurred") }
                content { string(not(containsString("db-password-42"))) }
            }
    }

    @Test
    fun `a wrapped transient database connection failure answers 503`() {
        whenever(eventCommands.createEvent(any(), anyOrNull(), any()))
            .thenThrow(
                IllegalStateException(
                    "Could not start transaction",
                    SQLTransientConnectionException("pool exhausted"),
                ),
            )

        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "Description", "publicationState": "PUBLISHED"}""")
            }.andExpect {
                status { isServiceUnavailable() }
                jsonPath("$.code") { value("database_unavailable") }
                jsonPath("$.detail") { value("A database connection is temporarily unavailable") }
            }
    }

    // ---------------------------------------------------------------- failures detected by Spring MVC

    @Test
    fun `a body that is not valid JSON is a malformed request`() {
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film",""")
            }.andExpect {
                status { isBadRequest() }
                content { contentType(MediaType.APPLICATION_PROBLEM_JSON) }
                jsonPath("$.code") { value("malformed_request") }
            }
    }

    @Test
    fun `a body with an unknown property is a malformed request`() {
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "Film", "description": "D", "publicationState": "PUBLISHED", "price": 10}""")
            }.andExpect {
                status { isBadRequest() }
                jsonPath("$.code") { value("malformed_request") }
            }
    }

    @Test
    fun `a numeric event title is a malformed request`() {
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": 42, "description": "D", "publicationState": "PUBLISHED"}""")
            }.andExpect {
                status { isBadRequest() }
                jsonPath("$.code") { value("malformed_request") }
            }
    }

    @Test
    fun `a body in another media type answers 415`() {
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                contentType = MediaType.TEXT_PLAIN
                content = "title=Film"
            }.andExpect {
                status { isUnsupportedMediaType() }
                jsonPath("$.code") { value("unsupported_media_type") }
            }
    }

    @Test
    fun `an unsupported method answers 405 with the allowed methods`() {
        mvc.put("/events") { asOrganiser() }.andExpect {
            status { isMethodNotAllowed() }
            header { string(HttpHeaders.ALLOW, "POST") }
            jsonPath("$.code") { value("method_not_allowed") }
        }
    }

    @Test
    fun `an unknown route answers 404`() {
        mvc.get("/no-such-resource").andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("not_found") }
        }
    }

    @Test
    fun `a blank identifier in the path is an invalid parameter`() {
        mvc.get("/sessions/{sessionId}", " ").andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("invalid_parameter") }
        }
    }

    // ---------------------------------------------------------------- answered by the servlet filters

    @Test
    fun `a body larger than the configured limit answers 413 before reaching the controller`() {
        mvc
            .post("/events") {
                asOrganiser()
                idempotencyKey()
                jsonBody("""{"title": "${"x".repeat(1024 * 1024)}", "description": "D", "publicationState": "PUBLISHED"}""")
            }.andExpect {
                status { isPayloadTooLarge() }
                jsonPath("$.code") { value("content_too_large") }
            }
    }

    @Test
    fun `a safe request id is echoed back on the response`() {
        mvc.get("/no-such-resource") { header("X-Request-Id", "req-42") }.andExpect {
            header { string("X-Request-Id", "req-42") }
        }
    }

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
