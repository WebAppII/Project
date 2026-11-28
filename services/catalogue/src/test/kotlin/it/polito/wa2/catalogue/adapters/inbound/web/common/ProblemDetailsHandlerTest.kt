package it.polito.wa2.catalogue.adapters.inbound.web.common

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
import jakarta.servlet.http.HttpServletRequest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import org.springframework.beans.TypeMismatchException
import java.beans.PropertyChangeEvent
import org.springframework.http.HttpHeaders
import org.springframework.http.HttpStatus
import org.springframework.http.HttpStatusCode
import org.springframework.http.converter.HttpMessageNotReadableException
import org.springframework.mock.web.MockHttpServletRequest
import org.springframework.validation.FieldError
import org.springframework.validation.BeanPropertyBindingResult
import org.springframework.web.bind.MethodArgumentNotValidException
import org.springframework.web.context.request.ServletWebRequest
import org.springframework.http.converter.json.MappingJacksonInputMessage
import java.io.ByteArrayInputStream

class ProblemDetailsHandlerTest {
    private val handler = TestableProblemDetailsHandler()
    private val request = MockHttpServletRequest("GET", "/test")

    @Test
    fun `maps client validation authentication and contention failures to stable problem codes`() {
        assertCode(
            handler.resourceNotFound(ResourceNotFoundException("Seating plan", "p-1"), request),
            404,
            "seating_plan_not_found"
        )
        assertCode(handler.unsupportedVersion(UnsupportedApiVersionException("2"), request), 400, "unsupported_api_version")
        assertCode(
            handler.invalidIdempotencyKey(MissingOrInvalidIdempotencyKeyException("bad"), request),
            400,
            "invalid_idempotency_key"
        )
        assertCode(handler.invalidParameter(InvalidRequestParameterException("id", "bad"), request), 400, "invalid_parameter")
        assertCode(handler.validationFailed(DomainValidationException("bad data"), request), 422, "validation_failed")
        assertCode(handler.invalidField(InvalidRequestFieldException("startsAt", "bad"), request), 422, "validation_failed")
        assertCode(handler.idempotencyKeyReused(IdempotencyKeyReusedException("key"), request), 422, "idempotency_key_reused")
        assertCode(handler.preconditionRequired(MissingPreconditionException(), request), 428, "precondition_required")
        assertCode(handler.unauthenticated(AuthenticationRequiredException(), request), 401, "unauthorized")
        assertCode(handler.forbidden(ForbiddenOperationException("denied"), request), 403, "forbidden")
        assertCode(
            handler.invalidTransition(
                InvalidSessionStateTransitionException(SessionId("s1"), SessionStatus.DRAFT, SessionStatus.READY),
                request
            ),
            409,
            "invalid_state_transition"
        )
        assertCode(
            handler.invalidEventTransition(
                InvalidEventStateTransitionException(
                    EventId("e1"),
                    EventPublicationState.ARCHIVED,
                    EventPublicationState.PUBLISHED
                ),
                request
            ),
            409,
            "invalid_state_transition"
        )
        assertCode(handler.conflict(ResourceConflictException("conflict"), request), 409, "conflict")
        assertCode(
            handler.eventNotPublished(EventNotPublishedException(EventId("e1"), EventPublicationState.DRAFT), request),
            409,
            "event_not_published"
        )
        assertCode(
            handler.idempotencyKeyInProgress(IdempotencyKeyInProgressException("key"), request),
            409,
            "idempotency_key_in_progress"
        )
        assertCode(
            handler.preconditionFailed(ConcurrentModificationException("stale"), request),
            412,
            "precondition_failed"
        )
        val unexpected = handler.unexpected(IllegalStateException("private detail"), request)
        assertCode(unexpected, 500, "internal_error")
        assertEquals("An unexpected internal error occurred", unexpected.body?.detail)
    }

    @Test
    fun `maps bean validation errors and framework failures`() {
        val binding = BeanPropertyBindingResult(Any(), "body")
        binding.addError(FieldError("body", "title", "", false, arrayOf("NotBlank"), null, null))
        binding.addError(FieldError("body", "price", "", false, arrayOf("Pattern"), null, "must match"))
        binding.addError(FieldError("body", "length", "", false, arrayOf("Size"), null, null))
        binding.addError(FieldError("body", "unknown", "", false, arrayOf("SomeConstraint"), null, "invalid"))
        val method = javaClass.getDeclaredMethod("validationTarget", String::class.java)
        val exception = MethodArgumentNotValidException(
            org.springframework.core.MethodParameter(method, 0),
            binding
        )
        val invalid = handler.handleValidation(
            exception,
            HttpHeaders(),
            HttpStatus.UNPROCESSABLE_ENTITY,
            ServletWebRequest(request)
        )
        assertNotNull(invalid)
        assertEquals(422, invalid.statusCode.value())
        val errors = (invalid.body as org.springframework.http.ProblemDetail).properties?.get("errors") as List<*>
        assertEquals(4, errors.size)
        assertEquals(
            listOf(
                mapOf("field" to "title", "code" to "required", "detail" to "is invalid"),
                mapOf("field" to "price", "code" to "invalid_format", "detail" to "must match"),
                mapOf("field" to "length", "code" to "invalid_size", "detail" to "is invalid"),
                mapOf("field" to "unknown", "code" to "some_constraint", "detail" to "invalid")
            ),
            errors
        )
        val validationCode = ProblemDetailsHandler::class.java.getDeclaredMethod(
            "validationCode",
            String::class.java
        ).apply { isAccessible = true }
        assertEquals("invalid", validationCode.invoke(handler, null))

        val mismatch = handler.handleInternal(
            TypeMismatchException(PropertyChangeEvent(this, "limit", "old", "bad"), String::class.java),
            null,
            HttpHeaders(),
            HttpStatus.BAD_REQUEST,
            ServletWebRequest(request)
        )
        assertNotNull(mismatch)
        assertEquals("invalid_parameter", (mismatch.body as org.springframework.http.ProblemDetail).properties?.get("code"))

        val malformed = handler.handleInternal(
            IllegalArgumentException("malformed"),
            null,
            HttpHeaders(),
            HttpStatus.BAD_REQUEST,
            ServletWebRequest(request)
        )
        assertEquals("malformed_request", (malformed?.body as org.springframework.http.ProblemDetail).properties?.get("code"))

        val payloadTooLarge = handler.handleInternal(
            IllegalArgumentException("large"),
            null,
            HttpHeaders(),
            HttpStatus.PAYLOAD_TOO_LARGE,
            ServletWebRequest(request)
        )
        assertEquals(
            "content_too_large",
            (payloadTooLarge?.body as org.springframework.http.ProblemDetail).properties?.get("code")
        )

        val unknownStatus = handler.handleInternal(
            IllegalArgumentException("unknown"),
            null,
            HttpHeaders(),
            HttpStatusCode.valueOf(599),
            ServletWebRequest(request)
        )
        assertEquals("http_599", (unknownStatus?.body as org.springframework.http.ProblemDetail).properties?.get("code"))

        val existing = org.springframework.http.ProblemDetail.forStatus(HttpStatus.I_AM_A_TEAPOT).apply {
            setProperty("code", "already_enriched")
        }
        val preserved = handler.handleInternal(
            IllegalArgumentException("existing"),
            existing,
            HttpHeaders(),
            HttpStatus.I_AM_A_TEAPOT,
            ServletWebRequest(request)
        )
        assertEquals("already_enriched", (preserved?.body as org.springframework.http.ProblemDetail).properties?.get("code"))
    }

    @Test
    fun `maps oversized and unreadable JSON messages`() {
        val input = MappingJacksonInputMessage(ByteArrayInputStream(byteArrayOf()), HttpHeaders())
        val tooLarge = HttpMessageNotReadableException(
            "oversized",
            RequestBodyTooLargeException(4),
            input
        )
        val oversizedResponse = handler.handleNotReadable(
            tooLarge,
            HttpHeaders(),
            HttpStatus.BAD_REQUEST,
            ServletWebRequest(request)
        )
        assertNotNull(oversizedResponse)
        assertEquals(413, oversizedResponse.statusCode.value())

        val malformed = handler.handleNotReadable(
            HttpMessageNotReadableException("malformed", input),
            HttpHeaders(),
            HttpStatus.BAD_REQUEST,
            ServletWebRequest(request)
        )
        assertNotNull(malformed)
        assertEquals(HttpStatus.BAD_REQUEST, malformed.statusCode)
    }

    private fun validationTarget(value: String) = value

    private fun assertCode(
        response: org.springframework.http.ResponseEntity<org.springframework.http.ProblemDetail>,
        status: Int,
        code: String
    ) {
        assertEquals(status, response.statusCode.value())
        assertEquals(code, response.body?.properties?.get("code"))
        assertEquals("/test", response.body?.instance?.path)
    }

    private class TestableProblemDetailsHandler : ProblemDetailsHandler() {
        fun handleValidation(
            ex: MethodArgumentNotValidException,
            headers: HttpHeaders,
            status: HttpStatusCode,
            request: org.springframework.web.context.request.WebRequest
        ) = super.handleMethodArgumentNotValid(ex, headers, status, request)

        fun handleNotReadable(
            ex: HttpMessageNotReadableException,
            headers: HttpHeaders,
            status: HttpStatusCode,
            request: org.springframework.web.context.request.WebRequest
        ) = super.handleHttpMessageNotReadable(ex, headers, status, request)

        fun handleInternal(
            ex: Exception,
            body: Any?,
            headers: HttpHeaders,
            status: HttpStatusCode,
            request: org.springframework.web.context.request.WebRequest
        ) = super.handleExceptionInternal(ex, body, headers, status, request)
    }
}
