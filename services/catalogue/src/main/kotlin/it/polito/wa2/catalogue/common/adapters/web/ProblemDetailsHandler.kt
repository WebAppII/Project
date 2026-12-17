package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.application.ForbiddenOperationException
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.ResourceConflictException
import it.polito.wa2.catalogue.common.domain.ResourceNotFoundException
import it.polito.wa2.catalogue.events.domain.EventNotPublishedException
import it.polito.wa2.catalogue.events.domain.InvalidEventStateTransitionException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.idempotency.application.MissingOrInvalidIdempotencyKeyException
import it.polito.wa2.catalogue.sessions.domain.InvalidSessionStateTransitionException
import jakarta.servlet.http.HttpServletRequest
import org.slf4j.LoggerFactory
import org.slf4j.event.Level
import org.springframework.beans.TypeMismatchException
import org.springframework.http.HttpHeaders
import org.springframework.http.HttpStatus
import org.springframework.http.HttpStatusCode
import org.springframework.http.MediaType
import org.springframework.http.ProblemDetail
import org.springframework.http.ResponseEntity
import org.springframework.http.converter.HttpMessageNotReadableException
import org.springframework.web.bind.MethodArgumentNotValidException
import org.springframework.web.bind.MissingServletRequestParameterException
import org.springframework.web.bind.annotation.ExceptionHandler
import org.springframework.web.bind.annotation.RestControllerAdvice
import org.springframework.web.context.request.ServletWebRequest
import org.springframework.web.context.request.WebRequest
import org.springframework.web.servlet.mvc.method.annotation.ResponseEntityExceptionHandler
import java.net.URI
import java.sql.SQLTransientConnectionException

/**
 * Maps Spring MVC exceptions to RFC 9457 problem documents with a stable `code` (L13).
 * Status code, problem type and log level are decided once per failure class, never in controllers.
 * Framework failures (binding, unsupported method, unreadable body, unknown route, ...) are handled by
 * [ResponseEntityExceptionHandler] and enriched with the same members.
 */
@RestControllerAdvice
class ProblemDetailsHandler : ResponseEntityExceptionHandler() {
    private val log = LoggerFactory.getLogger(ProblemDetailsHandler::class.java)

    // ---- client-owned failures -------------------------------------------------------------

    /** One problem class per resource: `session-not-found`, `venue-not-found`, `seating-plan-not-found`, ... */
    @ExceptionHandler(ResourceNotFoundException::class)
    fun resourceNotFound(
        ex: ResourceNotFoundException,
        request: HttpServletRequest,
    ): ResponseEntity<ProblemDetail> {
        val slug =
            ex.resource
                .trim()
                .lowercase()
                .replace(' ', '-')
        val problemClass =
            ProblemClass(
                HttpStatus.NOT_FOUND,
                "$slug-not-found",
                "${ex.resource} not found",
                "${slug.replace('-', '_')}_not_found",
                Level.DEBUG,
            )
        return problem(problemClass, ex, request)
    }

    @ExceptionHandler(UnsupportedApiVersionException::class)
    fun unsupportedVersion(
        ex: UnsupportedApiVersionException,
        request: HttpServletRequest,
    ) = problem(UNSUPPORTED_API_VERSION, ex, request)

    @ExceptionHandler(MissingOrInvalidIdempotencyKeyException::class)
    fun invalidIdempotencyKey(
        ex: MissingOrInvalidIdempotencyKeyException,
        request: HttpServletRequest,
    ) = problem(INVALID_IDEMPOTENCY_KEY, ex, request)

    @ExceptionHandler(InvalidRequestParameterException::class)
    fun invalidParameter(
        ex: InvalidRequestParameterException,
        request: HttpServletRequest,
    ) = problem(INVALID_PARAMETER, ex, request)

    @ExceptionHandler(DomainValidationException::class)
    fun validationFailed(
        ex: DomainValidationException,
        request: HttpServletRequest,
    ) = problem(VALIDATION_FAILED, ex, request)

    @ExceptionHandler(InvalidRequestFieldException::class)
    fun invalidField(
        ex: InvalidRequestFieldException,
        request: HttpServletRequest,
    ) = problem(VALIDATION_FAILED, ex, request)

    @ExceptionHandler(IdempotencyKeyReusedException::class)
    fun idempotencyKeyReused(
        ex: IdempotencyKeyReusedException,
        request: HttpServletRequest,
    ) = problem(IDEMPOTENCY_KEY_REUSED, ex, request)

    @ExceptionHandler(MissingPreconditionException::class)
    fun preconditionRequired(
        ex: MissingPreconditionException,
        request: HttpServletRequest,
    ) = problem(PRECONDITION_REQUIRED, ex, request)

    @ExceptionHandler(AuthenticationRequiredException::class)
    fun unauthenticated(
        ex: AuthenticationRequiredException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.UNAUTHORIZED, ex, request)

    /** The caller is authenticated but neither owns the resource nor is an administrator. */
    @ExceptionHandler(ForbiddenOperationException::class)
    fun forbidden(
        ex: ForbiddenOperationException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.FORBIDDEN, ex, request)

    /**
     * Reports all field violations from a `@Valid` request body in one 422 response.
     * Each entry in `errors[]` contains `field`, `code`, and `detail` (L16).
     */
    override fun handleMethodArgumentNotValid(
        ex: MethodArgumentNotValidException,
        headers: HttpHeaders,
        status: HttpStatusCode,
        request: WebRequest,
    ): ResponseEntity<Any>? {
        val errors =
            ex.bindingResult.fieldErrors.map { fieldError ->
                mapOf(
                    "field" to fieldError.field,
                    "code" to validationCode(fieldError.code),
                    "detail" to (fieldError.defaultMessage ?: "is invalid"),
                )
            }
        val servletRequest = (request as ServletWebRequest).request
        val response =
            problem(
                VALIDATION_FAILED,
                ex,
                servletRequest,
                detail = "The request body has ${errors.size} invalid field(s)",
            )
        checkNotNull(response.body).setProperty(ERRORS, errors)
        @Suppress("UNCHECKED_CAST")
        return response as ResponseEntity<Any>
    }

    /**
     * An unreadable body is a 400, except when [RequestBodyLimitFilter] stopped reading it because it exceeded
     * the size limit: that is a 413 (L12).
     */
    override fun handleHttpMessageNotReadable(
        ex: HttpMessageNotReadableException,
        headers: HttpHeaders,
        status: HttpStatusCode,
        request: WebRequest,
    ): ResponseEntity<Any>? {
        val tooLarge =
            generateSequence<Throwable>(ex) { it.cause }
                .filterIsInstance<RequestBodyTooLargeException>()
                .firstOrNull()
                ?: return super.handleHttpMessageNotReadable(ex, headers, status, request)
        val servletRequest = (request as ServletWebRequest).request
        @Suppress("UNCHECKED_CAST")
        return problem(ProblemTypes.CONTENT_TOO_LARGE, tooLarge, servletRequest) as ResponseEntity<Any>
    }

    // ---- contention ------------------------------------------------------------------------

    @ExceptionHandler(InvalidSessionStateTransitionException::class)
    fun invalidTransition(
        ex: InvalidSessionStateTransitionException,
        request: HttpServletRequest,
    ) = problem(INVALID_STATE_TRANSITION, ex, request)

    @ExceptionHandler(InvalidEventStateTransitionException::class)
    fun invalidEventTransition(
        ex: InvalidEventStateTransitionException,
        request: HttpServletRequest,
    ) = problem(INVALID_STATE_TRANSITION, ex, request)

    @ExceptionHandler(ResourceConflictException::class)
    fun conflict(
        ex: ResourceConflictException,
        request: HttpServletRequest,
    ) = problem(CONFLICT, ex, request)

    @ExceptionHandler(EventNotPublishedException::class)
    fun eventNotPublished(
        ex: EventNotPublishedException,
        request: HttpServletRequest,
    ) = problem(EVENT_NOT_PUBLISHED, ex, request)

    @ExceptionHandler(IdempotencyKeyInProgressException::class)
    fun idempotencyKeyInProgress(
        ex: IdempotencyKeyInProgressException,
        request: HttpServletRequest,
    ) = problem(IDEMPOTENCY_KEY_IN_PROGRESS, ex, request)

    @ExceptionHandler(ConcurrentModificationException::class)
    fun preconditionFailed(
        ex: ConcurrentModificationException,
        request: HttpServletRequest,
    ) = problem(PRECONDITION_FAILED, ex, request)

    // ---- our bugs ----------------------------------------------------------------------------

    /**
     * Catches whatever no specific handler claimed: full exception in the log (with the correlation id
     * from the MDC), only the class outside.
     */
    @ExceptionHandler(Exception::class)
    fun unexpected(
        ex: Exception,
        request: HttpServletRequest,
    ): ResponseEntity<ProblemDetail> {
        // Spring or Hibernate can wrap a transient connection failure (L17).
        val connectionUnavailable =
            generateSequence<Throwable>(ex) { it.cause }
                .any { it is SQLTransientConnectionException }

        if (connectionUnavailable) {
            log.error("Database connection unavailable on {} {}", request.method, request.requestURI, ex)
            return problem(
                DATABASE_UNAVAILABLE,
                request = request,
                detail = "A database connection is temporarily unavailable",
            )
        }
        log.error("Unhandled exception on {} {}", request.method, request.requestURI, ex)
        return problem(INTERNAL_ERROR, request = request, detail = "An unexpected internal error occurred")
    }

    /**
     * Enriches the problem documents built by the framework for its own failures with the same
     * `type`/`code` conventions, so the client always parses a single format.
     */
    override fun handleExceptionInternal(
        ex: Exception,
        body: Any?,
        headers: HttpHeaders,
        statusCode: HttpStatusCode,
        request: WebRequest,
    ): ResponseEntity<Any>? {
        val problem = (body as? ProblemDetail) ?: ProblemDetail.forStatus(statusCode)
        if (problem.properties?.containsKey(CODE) != true) {
            val (slug, title) = frameworkProblemClass(ex, statusCode)
            problem.type = problemType(slug.replace('_', '-'))
            title?.let { problem.title = it }
            problem.setProperty(CODE, slug)
        }
        // The contract requires `instance` on every problem document, framework failures included
        if (problem.instance == null) {
            (request as? ServletWebRequest)?.request?.requestURI?.let { problem.instance = URI.create(it) }
        }
        problem.withRequestId()
        log.debug("Framework rejected request with {}: {}", statusCode.value(), ex.message)
        return super.handleExceptionInternal(ex, problem, headers, statusCode, request)
    }

    /**
     * Code (and title, when it differs from the reason phrase) of a failure detected by the framework.
     */
    private fun frameworkProblemClass(
        ex: Exception,
        statusCode: HttpStatusCode,
    ): Pair<String, String?> =
        when {
            ex is TypeMismatchException || ex is MissingServletRequestParameterException -> {
                INVALID_PARAMETER.code to INVALID_PARAMETER.title
            }

            statusCode.value() == HttpStatus.BAD_REQUEST.value() -> {
                "malformed_request" to "Malformed request"
            }

            statusCode.value() == HttpStatus.PAYLOAD_TOO_LARGE.value() -> {
                ProblemTypes.CONTENT_TOO_LARGE.code to ProblemTypes.CONTENT_TOO_LARGE.title
            }

            else -> {
                (HttpStatus.resolve(statusCode.value())?.name?.lowercase() ?: "http_${statusCode.value()}") to null
            }
        }

    private fun problem(
        problemClass: ProblemClass,
        ex: Exception? = null,
        request: HttpServletRequest,
        detail: String = ex?.message ?: problemClass.title,
    ): ResponseEntity<ProblemDetail> {
        if (ex != null) {
            log
                .atLevel(problemClass.level)
                .log("{} on {} {}: {}", problemClass.code, request.method, request.requestURI, detail)
        }
        val body =
            ProblemDetail.forStatusAndDetail(problemClass.status, detail).apply {
                type = problemType(problemClass.type)
                title = problemClass.title
                instance = URI.create(request.requestURI)
                setProperty(CODE, problemClass.code)
                withRequestId()
            }
        return ResponseEntity
            .status(problemClass.status)
            .contentType(MediaType.APPLICATION_PROBLEM_JSON)
            .body(body)
    }

    private fun problemType(slug: String) = ProblemTypes.typeUri(slug)

    /**
     * Adds the correlation id of the request, the link between the problem the client sees and the log
     * records of the failure (L13): for a 500 it is the only detail the client receives.
     */
    private fun ProblemDetail.withRequestId() {
        CorrelationIdFilter.currentRequestId()?.let { setProperty(ProblemTypes.REQUEST_ID, it) }
    }

    /** Stable API code of a Bean Validation constraint (`NotBlank` -> `required`, `Pattern` -> `invalid_format`). */
    private fun validationCode(constraint: String?): String =
        when (constraint) {
            "NotBlank", "NotEmpty", "NotNull" -> "required"
            "Pattern" -> "invalid_format"
            "Size" -> "invalid_size"
            null -> "invalid"
            else -> constraint.replace(Regex("([a-z])([A-Z])"), "$1_$2").lowercase()
        }

    private companion object {
        const val CODE = "code"
        const val ERRORS = "errors"

        val UNSUPPORTED_API_VERSION =
            ProblemClass(
                HttpStatus.BAD_REQUEST,
                "unsupported-api-version",
                "Unsupported API version",
                "unsupported_api_version",
                Level.DEBUG,
            )
        val INVALID_IDEMPOTENCY_KEY =
            ProblemClass(
                HttpStatus.BAD_REQUEST,
                "invalid-idempotency-key",
                "Invalid Idempotency-Key",
                "invalid_idempotency_key",
                Level.DEBUG,
            )
        val INVALID_PARAMETER =
            ProblemClass(HttpStatus.BAD_REQUEST, "invalid-parameter", "Invalid request parameter", "invalid_parameter", Level.DEBUG)
        val VALIDATION_FAILED =
            ProblemClass(HttpStatus.UNPROCESSABLE_ENTITY, "validation-failed", "Validation failed", "validation_failed", Level.DEBUG)
        val IDEMPOTENCY_KEY_REUSED =
            ProblemClass(
                HttpStatus.UNPROCESSABLE_ENTITY,
                "idempotency-key-reused",
                "Idempotency-Key reused",
                "idempotency_key_reused",
                Level.DEBUG,
            )
        val PRECONDITION_REQUIRED =
            ProblemClass(
                HttpStatus.PRECONDITION_REQUIRED,
                "precondition-required",
                "Precondition required",
                "precondition_required",
                Level.DEBUG,
            )
        val INVALID_STATE_TRANSITION =
            ProblemClass(
                HttpStatus.CONFLICT,
                "invalid-state-transition",
                "Invalid state transition",
                "invalid_state_transition",
                Level.INFO,
            )
        val CONFLICT = ProblemClass(HttpStatus.CONFLICT, "conflict", "Conflict with the current state", "conflict", Level.INFO)
        val EVENT_NOT_PUBLISHED =
            ProblemClass(HttpStatus.CONFLICT, "event-not-published", "Event not published", "event_not_published", Level.INFO)
        val IDEMPOTENCY_KEY_IN_PROGRESS =
            ProblemClass(
                HttpStatus.CONFLICT,
                "idempotency-key-in-progress",
                "Request in progress",
                "idempotency_key_in_progress",
                Level.INFO,
            )
        val PRECONDITION_FAILED =
            ProblemClass(HttpStatus.PRECONDITION_FAILED, "precondition-failed", "Precondition failed", "precondition_failed", Level.INFO)
        val DATABASE_UNAVAILABLE =
            ProblemClass(
                HttpStatus.SERVICE_UNAVAILABLE,
                "database-unavailable",
                "Database temporarily unavailable",
                "database_unavailable",
                Level.ERROR,
            )
        val INTERNAL_ERROR =
            ProblemClass(HttpStatus.INTERNAL_SERVER_ERROR, "internal-error", "Internal server error", "internal_error", Level.ERROR)
    }
}
