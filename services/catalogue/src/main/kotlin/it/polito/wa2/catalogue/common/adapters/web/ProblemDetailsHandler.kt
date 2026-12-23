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
import org.springframework.beans.TypeMismatchException
import org.springframework.http.HttpHeaders
import org.springframework.http.HttpStatus
import org.springframework.http.HttpStatusCode
import org.springframework.http.MediaType
import org.springframework.http.ProblemDetail
import org.springframework.http.ResponseEntity
import org.springframework.http.converter.HttpMessageNotReadableException
import org.springframework.web.accept.InvalidApiVersionException
import org.springframework.web.bind.MethodArgumentNotValidException
import org.springframework.web.bind.MissingServletRequestParameterException
import org.springframework.web.bind.annotation.ExceptionHandler
import org.springframework.web.bind.annotation.RestControllerAdvice
import org.springframework.web.context.request.ServletWebRequest
import org.springframework.web.context.request.WebRequest
import org.springframework.web.servlet.mvc.method.annotation.ResponseEntityExceptionHandler
import java.net.URI
import java.sql.SQLException
import java.sql.SQLTransientConnectionException

/**
 * Maps Spring MVC exceptions to RFC 9457 problem documents with a stable `code` (L13).
 * Status code, problem type and log level are decided once per failure class in [ProblemTypes], never in
 * controllers: this class only maps each exception to its failure class.
 * Framework failures (binding, unsupported method, unreadable body, unknown route, ...) are handled by
 * [ResponseEntityExceptionHandler] and enriched with the same members.
 */
@RestControllerAdvice
class ProblemDetailsHandler : ResponseEntityExceptionHandler() {
    private val log = LoggerFactory.getLogger(ProblemDetailsHandler::class.java)

    private companion object {
        /** SQLSTATE of a statement PostgreSQL cancelled, here because it exceeded `statement_timeout`. */
        const val QUERY_CANCELED = "57014"
    }

    // ---- client-owned failures -------------------------------------------------------------

    /** One problem class per resource, see [ProblemTypes.notFound]. */
    @ExceptionHandler(ResourceNotFoundException::class)
    fun resourceNotFound(
        ex: ResourceNotFoundException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.notFound(ex.resource), ex, request)

    /**
     * An `X-API-Version` the central strategy ([it.polito.wa2.catalogue.config.ApiVersionConfig]) rejected,
     * unsupported or malformed. More specific than the generic `ErrorResponseException` handling inherited
     * from [ResponseEntityExceptionHandler], which would report it as `malformed_request`.
     */
    @ExceptionHandler(InvalidApiVersionException::class)
    fun unsupportedVersion(
        ex: InvalidApiVersionException,
        request: HttpServletRequest,
    ) = problem(
        ProblemTypes.UNSUPPORTED_API_VERSION,
        ex,
        request,
        detail = "Unsupported API version: '${ex.version}'. Supported version is '${ApiHeaders.SUPPORTED_VERSION}'",
    )

    @ExceptionHandler(MissingOrInvalidIdempotencyKeyException::class)
    fun invalidIdempotencyKey(
        ex: MissingOrInvalidIdempotencyKeyException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.INVALID_IDEMPOTENCY_KEY, ex, request)

    @ExceptionHandler(InvalidRequestParameterException::class)
    fun invalidParameter(
        ex: InvalidRequestParameterException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.INVALID_PARAMETER, ex, request)

    @ExceptionHandler(DomainValidationException::class)
    fun validationFailed(
        ex: DomainValidationException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.VALIDATION_FAILED, ex, request)

    @ExceptionHandler(InvalidRequestFieldException::class)
    fun invalidField(
        ex: InvalidRequestFieldException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.VALIDATION_FAILED, ex, request)

    /** A query parameter outside its contract: a 422 naming the parameter in `errors[]` (L16). */
    @ExceptionHandler(InvalidQueryParameterException::class)
    fun invalidQueryParameter(
        ex: InvalidQueryParameterException,
        request: HttpServletRequest,
    ): ResponseEntity<ProblemDetail> {
        val response = problem(ProblemTypes.VALIDATION_FAILED, ex, request)
        checkNotNull(response.body).setProperty(
            ProblemTypes.ERRORS,
            listOf(mapOf("field" to ex.parameter, "code" to "invalid_value", "detail" to ex.reason)),
        )
        return response
    }

    @ExceptionHandler(IdempotencyKeyReusedException::class)
    fun idempotencyKeyReused(
        ex: IdempotencyKeyReusedException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.IDEMPOTENCY_KEY_REUSED, ex, request)

    @ExceptionHandler(MissingPreconditionException::class)
    fun preconditionRequired(
        ex: MissingPreconditionException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.PRECONDITION_REQUIRED, ex, request)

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
                ProblemTypes.VALIDATION_FAILED,
                ex,
                servletRequest,
                detail = "The request body has ${errors.size} invalid field(s)",
            )
        checkNotNull(response.body).setProperty(ProblemTypes.ERRORS, errors)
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
    ) = problem(ProblemTypes.INVALID_STATE_TRANSITION, ex, request)

    @ExceptionHandler(InvalidEventStateTransitionException::class)
    fun invalidEventTransition(
        ex: InvalidEventStateTransitionException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.INVALID_STATE_TRANSITION, ex, request)

    @ExceptionHandler(ResourceConflictException::class)
    fun conflict(
        ex: ResourceConflictException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.CONFLICT, ex, request)

    @ExceptionHandler(EventNotPublishedException::class)
    fun eventNotPublished(
        ex: EventNotPublishedException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.EVENT_NOT_PUBLISHED, ex, request)

    @ExceptionHandler(IdempotencyKeyInProgressException::class)
    fun idempotencyKeyInProgress(
        ex: IdempotencyKeyInProgressException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.IDEMPOTENCY_KEY_IN_PROGRESS, ex, request)

    @ExceptionHandler(ConcurrentModificationException::class)
    fun preconditionFailed(
        ex: ConcurrentModificationException,
        request: HttpServletRequest,
    ) = problem(ProblemTypes.PRECONDITION_FAILED, ex, request)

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

        // PostgreSQL cancelled a statement past its statement_timeout (SQLSTATE 57014, query_canceled)
        val statementTimedOut =
            generateSequence<Throwable>(ex) { it.cause }
                .any { it is SQLException && it.sqlState == QUERY_CANCELED }

        if (statementTimedOut) {
            log.error("Database statement timed out on {} {}", request.method, request.requestURI, ex)
            return problem(
                ProblemTypes.DATABASE_TIMEOUT,
                request = request,
                detail = "A database statement took longer than its budget",
            )
        }
        if (connectionUnavailable) {
            log.error("Database connection unavailable on {} {}", request.method, request.requestURI, ex)
            return problem(
                ProblemTypes.DATABASE_UNAVAILABLE,
                request = request,
                detail = "A database connection is temporarily unavailable",
            )
        }
        log.error("Unhandled exception on {} {}", request.method, request.requestURI, ex)
        return problem(ProblemTypes.INTERNAL_ERROR, request = request, detail = "An unexpected internal error occurred")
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
        if (problem.properties?.containsKey(ProblemTypes.CODE) != true) {
            val (slug, title) = frameworkProblemClass(ex, statusCode)
            problem.type = problemType(slug.replace('_', '-'))
            title?.let { problem.title = it }
            problem.setProperty(ProblemTypes.CODE, slug)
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
                ProblemTypes.INVALID_PARAMETER.code to ProblemTypes.INVALID_PARAMETER.title
            }

            statusCode.value() == HttpStatus.BAD_REQUEST.value() -> {
                ProblemTypes.MALFORMED_REQUEST.code to ProblemTypes.MALFORMED_REQUEST.title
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
                setProperty(ProblemTypes.CODE, problemClass.code)
                withRequestId()
            }
        val response =
            ResponseEntity
                .status(problemClass.status)
                .contentType(MediaType.APPLICATION_PROBLEM_JSON)
        // A retryable class tells the client when to try again, in delay-seconds
        problemClass.retryAfter?.let { response.header(HttpHeaders.RETRY_AFTER, it.seconds.toString()) }
        return response.body(body)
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
}
