package it.polito.wa2.catalogue.common.adapters.web

import org.springframework.beans.TypeMismatchException
import org.springframework.http.HttpHeaders
import org.springframework.http.HttpStatus
import org.springframework.http.HttpStatusCode
import org.springframework.http.ProblemDetail
import org.springframework.http.ResponseEntity
import org.springframework.http.converter.HttpMessageNotReadableException
import org.springframework.http.converter.json.MappingJacksonInputMessage
import org.springframework.mock.web.MockHttpServletRequest
import org.springframework.validation.BeanPropertyBindingResult
import org.springframework.validation.FieldError
import org.springframework.web.bind.MethodArgumentNotValidException
import org.springframework.web.context.request.ServletWebRequest
import java.beans.PropertyChangeEvent
import java.io.ByteArrayInputStream
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull

/**
 * Tests how [ProblemDetailsHandler] maps validation and framework errors to problem documents (L13).
 * Invokes the handler directly to check cases such as a body exceeding the limit while being read.
 * [ProblemDocumentWebTest] checks problem responses through Spring MVC.
 */
class ProblemDetailsHandlerTest {
    private val handler = TestableProblemDetailsHandler()
    private val request = ServletWebRequest(MockHttpServletRequest("POST", "/test"))

    @Test
    fun `every bean validation constraint is reported with a stable code`() {
        // Arrange
        val binding =
            BeanPropertyBindingResult(Any(), "body").apply {
                addError(FieldError("body", "title", "", false, arrayOf("NotBlank"), null, null))
                addError(FieldError("body", "amount", "", false, arrayOf("Pattern"), null, "must match"))
                addError(FieldError("body", "name", "", false, arrayOf("Size"), null, null))
                addError(FieldError("body", "seats", "", false, arrayOf("SomeConstraint"), null, "invalid"))
                addError(FieldError("body", "other", "", false, null, null, null))
            }
        val exception =
            MethodArgumentNotValidException(
                org.springframework.core.MethodParameter(javaClass.getDeclaredMethod("validationTarget", String::class.java), 0),
                binding,
            )

        // Act
        val response = assertNotNull(handler.handleValidation(exception, HttpHeaders(), HttpStatus.UNPROCESSABLE_ENTITY, request))

        // Assert
        assertEquals(
            listOf(
                mapOf("field" to "title", "code" to "required", "detail" to "is invalid"),
                mapOf("field" to "amount", "code" to "invalid_format", "detail" to "must match"),
                mapOf("field" to "name", "code" to "invalid_size", "detail" to "is invalid"),
                mapOf("field" to "seats", "code" to "some_constraint", "detail" to "invalid"),
                mapOf("field" to "other", "code" to "invalid", "detail" to "is invalid"),
            ),
            response.problem().properties?.get("errors"),
        )
    }

    @Test
    fun `an operation reached without an identity answers 401`() {
        // Arrange
        val servletRequest = MockHttpServletRequest("POST", "/events")

        // Act
        val response = handler.unauthenticated(AuthenticationRequiredException(), servletRequest)

        // Assert
        assertEquals(401, response.statusCode.value())
        assertEquals("unauthorized", response.body?.properties?.get("code"))
    }

    @Test
    fun `a framework type mismatch is an invalid parameter`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val response =
            handler.handleInternal(
                TypeMismatchException(PropertyChangeEvent(this, "limit", "old", "bad"), Int::class.java),
                null,
                HttpHeaders(),
                HttpStatus.BAD_REQUEST,
                request,
            )

        // Assert
        assertEquals("invalid_parameter", response.code())
    }

    @Test
    fun `other framework failures get their code from the status`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val codes =
            listOf(HttpStatus.BAD_REQUEST, HttpStatus.PAYLOAD_TOO_LARGE, HttpStatusCode.valueOf(599)).map { status ->
                handler.handleInternal(IllegalArgumentException("framework"), null, HttpHeaders(), status, request).code()
            }

        // Assert
        assertEquals(listOf("malformed_request", "content_too_large", "http_599"), codes)
    }

    @Test
    fun `a code already present on a framework problem is preserved`() {
        // Arrange
        val existing = ProblemDetail.forStatus(HttpStatus.I_AM_A_TEAPOT).apply { setProperty("code", "already_enriched") }

        // Act
        val response = handler.handleInternal(IllegalArgumentException("x"), existing, HttpHeaders(), HttpStatus.I_AM_A_TEAPOT, request)

        // Assert
        assertEquals("already_enriched", response.code())
    }

    @Test
    fun `a body cut by the size limit while being streamed answers 413`() {
        // Arrange
        val input = MappingJacksonInputMessage(ByteArrayInputStream(byteArrayOf()), HttpHeaders())
        val cut = HttpMessageNotReadableException("oversized", RequestBodyTooLargeException(4), input)

        // Act
        val response = assertNotNull(handler.handleNotReadable(cut, HttpHeaders(), HttpStatus.BAD_REQUEST, request))

        // Assert
        assertEquals(413, response.statusCode.value())
        assertEquals("content_too_large", response.code())
    }

    @Suppress("unused")
    private fun validationTarget(value: String) = value

    private fun ResponseEntity<Any>.problem() = body as ProblemDetail

    private fun ResponseEntity<Any>?.code() = (this?.body as ProblemDetail).properties?.get("code")

    private class TestableProblemDetailsHandler : ProblemDetailsHandler() {
        fun handleValidation(
            ex: MethodArgumentNotValidException,
            headers: HttpHeaders,
            status: HttpStatusCode,
            request: ServletWebRequest,
        ) = super.handleMethodArgumentNotValid(ex, headers, status, request)

        fun handleNotReadable(
            ex: HttpMessageNotReadableException,
            headers: HttpHeaders,
            status: HttpStatusCode,
            request: ServletWebRequest,
        ) = super.handleHttpMessageNotReadable(ex, headers, status, request)

        fun handleInternal(
            ex: Exception,
            body: Any?,
            headers: HttpHeaders,
            status: HttpStatusCode,
            request: ServletWebRequest,
        ) = super.handleExceptionInternal(ex, body, headers, status, request)
    }
}
