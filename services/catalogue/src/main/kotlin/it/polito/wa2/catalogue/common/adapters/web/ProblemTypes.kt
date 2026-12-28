package it.polito.wa2.catalogue.common.adapters.web

import jakarta.servlet.http.HttpServletRequest
import jakarta.servlet.http.HttpServletResponse
import java.net.URI
import java.time.Duration
import org.slf4j.event.Level
import org.springframework.http.HttpStatus
import org.springframework.http.MediaType
import org.springframework.stereotype.Component
import tools.jackson.databind.ObjectMapper

/**
 * A failure class: its status, documented type, title, stable code and log level. [retryAfter], when set, is
 * sent as the `Retry-After` header: the time after which the server expects a retry may succeed (L11, L13).
 */
data class ProblemClass(
    val status: HttpStatus,
    val type: String,
    val title: String,
    val code: String,
    val level: Level,
    val retryAfter: Duration? = null,
)

/**
 * The catalogue of every RFC 9457 problem type Catalogue answers with (L13), used by [ProblemDetailsHandler]
 * and by the components that answer before Spring MVC (security filter chain, request body limit), so that
 * every failure uses the same document. Status, type, title, code and log level of a failure class are
 * decided here, once; the problem types documented in the OpenAPI contract are the ones listed below.
 */
object ProblemTypes {
    private const val BASE_URI = "https://api.example.com/problems"

    // ---- extension members ------------------------------------------------------------------
    // type, title, status, detail and instance are the standard members of RFC 9457; these are ours.

    /** Stable, machine-readable code of the failure class, e.g. `session_not_found`. */
    const val CODE = "code"

    /** Field violations of an invalid request body, each with `field`, `code` and `detail` (L16). */
    const val ERRORS = "errors"

    /**
     * Member carrying the correlation id of the request, the same value as the `X-Request-Id` response header,
     * so a client that shows the error can quote the id that finds it in the logs (L13).
     */
    const val REQUEST_ID = "requestId"

    /** Documented URI of the problem type [slug]. */
    fun typeUri(slug: String): URI = URI.create("$BASE_URI/$slug")

    // ---- 400 Bad Request ---------------------------------------------------------------------

    val MALFORMED_REQUEST =
        ProblemClass(HttpStatus.BAD_REQUEST, "malformed-request", "Malformed request", "malformed_request", Level.DEBUG)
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

    // ---- 401, 403 ----------------------------------------------------------------------------

    val UNAUTHORIZED = ProblemClass(HttpStatus.UNAUTHORIZED, "unauthorized", "Authentication required", "unauthorized", Level.DEBUG)
    val FORBIDDEN = ProblemClass(HttpStatus.FORBIDDEN, "forbidden", "Forbidden", "forbidden", Level.INFO)

    // ---- 404 Not Found -----------------------------------------------------------------------

    /** One problem class per resource: `session-not-found`, `venue-not-found`, `seating-plan-not-found`, ... */
    fun notFound(resource: String): ProblemClass {
        val slug = resource.trim().lowercase().replace(' ', '-')
        return ProblemClass(
            HttpStatus.NOT_FOUND,
            "$slug-not-found",
            "$resource not found",
            "${slug.replace('-', '_')}_not_found",
            Level.DEBUG,
        )
    }

    // ---- 409 Conflict ------------------------------------------------------------------------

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

    // ---- 412, 413, 422, 428 ------------------------------------------------------------------

    val PRECONDITION_FAILED =
        ProblemClass(HttpStatus.PRECONDITION_FAILED, "precondition-failed", "Precondition failed", "precondition_failed", Level.INFO)
    val CONTENT_TOO_LARGE = ProblemClass(HttpStatus.PAYLOAD_TOO_LARGE, "content-too-large", "Content too large", "content_too_large", Level.INFO)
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

    // ---- 5xx: our failures, logged at ERROR --------------------------------------------------

    /**
     * Recovery estimate of a 503 (L13: a dependency failure is retryable, and `Retry-After` tells the client
     * when). It equals the default connection timeout of the pool (`CATALOGUE_DB_CONN_TIMEOUT_MS`), the time a
     * request already waits for a connection before giving up. The contract documents the same value on its
     * `ServiceUnavailable` response.
     */
    val SERVICE_UNAVAILABLE_RETRY_AFTER: Duration = Duration.ofSeconds(5)

    /** A programming defect: no retry helps, so no `Retry-After`. */
    val INTERNAL_ERROR =
        ProblemClass(HttpStatus.INTERNAL_SERVER_ERROR, "internal-error", "Internal server error", "internal_error", Level.ERROR)
    val DATABASE_TIMEOUT =
        ProblemClass(
            HttpStatus.SERVICE_UNAVAILABLE,
            "database-timeout",
            "Database statement timed out",
            "database_timeout",
            Level.ERROR,
            retryAfter = SERVICE_UNAVAILABLE_RETRY_AFTER,
        )
    val DATABASE_UNAVAILABLE =
        ProblemClass(
            HttpStatus.SERVICE_UNAVAILABLE,
            "database-unavailable",
            "Database temporarily unavailable",
            "database_unavailable",
            Level.ERROR,
            retryAfter = SERVICE_UNAVAILABLE_RETRY_AFTER,
        )
}

/**
 * Writes a problem document directly on the servlet response, for failures detected outside Spring MVC
 * where the `@RestControllerAdvice` cannot intervene.
 */
@Component
class ProblemResponseWriter(
    private val objectMapper: ObjectMapper
) {

    fun write(
        request: HttpServletRequest,
        response: HttpServletResponse,
        problemClass: ProblemClass,
        detail: String
    ) {
        val body = linkedMapOf<String, Any>(
            "type" to problemClass.type.let { ProblemTypes.typeUri(it).toString() },
            "title" to problemClass.title,
            "status" to problemClass.status.value(),
            "detail" to detail,
            "instance" to request.requestURI,
        )
        // CorrelationIdFilter runs before the security chain and the body limit, so the id is already set
        CorrelationIdFilter.currentRequestId()?.let { body[ProblemTypes.REQUEST_ID] = it }
        body[ProblemTypes.CODE] = problemClass.code
        response.status = problemClass.status.value()
        response.contentType = MediaType.APPLICATION_PROBLEM_JSON_VALUE
        response.characterEncoding = Charsets.UTF_8.name()
        objectMapper.writeValue(response.outputStream, body)
    }
}
