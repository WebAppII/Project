package it.polito.wa2.catalogue.sessions.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import it.polito.wa2.catalogue.common.adapters.web.CorrelationIdFilter
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.common.adapters.web.Pagination
import it.polito.wa2.catalogue.common.adapters.web.callerOf
import it.polito.wa2.catalogue.common.adapters.web.optionalCallerOf
import it.polito.wa2.catalogue.common.adapters.web.parseParameter
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.sessions.application.SessionCommandService
import it.polito.wa2.catalogue.sessions.application.SessionPublicationService
import it.polito.wa2.catalogue.sessions.application.SessionQueryService
import it.polito.wa2.catalogue.sessions.domain.SessionId
import jakarta.validation.Valid
import java.net.URI
import java.security.Principal
import java.time.Duration
import org.springframework.http.CacheControl
import org.springframework.http.HttpHeaders
import org.springframework.http.HttpStatus
import org.springframework.http.MediaType
import org.springframework.http.ResponseEntity
import org.springframework.web.bind.annotation.GetMapping
import org.springframework.web.bind.annotation.PathVariable
import org.springframework.web.bind.annotation.PostMapping
import org.springframework.web.bind.annotation.PutMapping
import org.springframework.web.bind.annotation.RequestBody
import org.springframework.web.bind.annotation.RequestHeader
import org.springframework.web.bind.annotation.RequestParam
import org.springframework.web.bind.annotation.RestController

/**
 * REST controller exposing endpoints for catalogue sessions.
 */
@RestController
class SessionController(
    private val sessionQueryService: SessionQueryService,
    private val sessionCommandService: SessionCommandService,
    private val sessionPublicationService: SessionPublicationService,
) {
    /**
     * Retrieves a single session by its identifier, as visible to the caller (non-public sessions only to
     * their owner or an administrator, 404 otherwise), validating the API version header
     * and supporting conditional GET via `If-None-Match` / `ETag`. A public session (`READY`, of a
     * `PUBLISHED` event) may be cached for [SESSION_MAX_AGE]; any other session uses `no-store`.
     */
    @GetMapping("/sessions/{sessionId}", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun getSessionById(
        @PathVariable sessionId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_NONE_MATCH, required = false) ifNoneMatch: String?,
        principal: Principal?,
    ): ResponseEntity<SessionResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val (session, isPublic) =
            sessionQueryService.getVisibleSession(parseSessionId(sessionId), optionalCallerOf(principal))
        val etagValue = etagOf(session.version)
        val cacheControl =
            if (isPublic) {
                CacheControl.maxAge(SESSION_MAX_AGE).cachePublic()
            } else {
                CacheControl.noStore()
            }

        if (HttpPreconditions.matchesIfNoneMatch(ifNoneMatch, etagValue)) {
            return ResponseEntity
                .status(HttpStatus.NOT_MODIFIED)
                .eTag(etagValue)
                .cacheControl(cacheControl)
                .build()
        }

        return ResponseEntity
            .ok()
            .eTag(etagValue)
            .cacheControl(cacheControl)
            .body(session.toDto())
    }

    /**
     * Lists the `READY` sessions of a `PUBLISHED` event, ordered by `startsAt` and then `sessionId`, one keyset
     * page at a time (L11, L18). Public: the event of a draft is a 404, as for `GET /events/{eventId}`. The
     * page holds only public data, so it may be cached for [SESSION_MAX_AGE] like a single public session.
     */
    @GetMapping("/events/{eventId}/sessions", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun listEventSessions(
        @PathVariable eventId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestParam(name = "cursor", required = false) cursor: String?,
        @RequestParam(name = "limit", required = false) limit: Long?,
    ): ResponseEntity<SessionPageResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val pageSize = Pagination.limit(limit)
        val page =
            sessionQueryService.listPublicSessions(
                eventId = parseParameter("eventId") { EventId(eventId) },
                after = sessionPageKeyOf(cursor),
                limit = pageSize,
            )
        return ResponseEntity
            .ok()
            .cacheControl(CacheControl.maxAge(SESSION_MAX_AGE).cachePublic())
            .body(
                SessionPageResponseDto(
                    items = page.items.map { it.toDto() },
                    nextCursor = page.nextKey?.toCursor(),
                    limit = pageSize,
                ),
            )
    }

    /**
     * Replaces the configuration of a `DRAFT` session (optimistic locking through `If-Match`, L19).
     * PUT is idempotent by definition, so no `Idempotency-Key` is needed: repeating it with the new ETag
     * yields the same state, and repeating it with the old one is a 412.
     */
    @PutMapping(
        "/sessions/{sessionId}",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE],
    )
    fun replaceSession(
        @PathVariable sessionId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_MATCH, required = false) ifMatch: String?,
        @Valid @RequestBody body: SessionWriteRequestDto,
        principal: Principal?,
    ): ResponseEntity<SessionResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val session =
            sessionCommandService.replaceSession(
                caller = callerOf(principal),
                sessionId = parseSessionId(sessionId),
                expectedVersion = HttpPreconditions.expectedVersion(ifMatch),
                configuration = body.toDomain(),
            )
        return ResponseEntity
            .ok()
            .eTag(etagOf(session.version))
            .cacheControl(CacheControl.noStore())
            .body(session.toDto())
    }

    /**
     * Creates a `DRAFT` session of the event. Requires `Idempotency-Key`; a retry of a completed identical
     * request returns the stored `201` response.
     */
    @PostMapping(
        "/events/{eventId}/sessions",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE],
    )
    fun createSession(
        @PathVariable eventId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @Valid @RequestBody body: SessionWriteRequestDto,
        principal: Principal?,
    ): ResponseEntity<SessionResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val session =
            sessionCommandService
                .createSession(
                    caller = callerOf(principal),
                    eventId = parseParameter("eventId") { EventId(eventId) },
                    rawIdempotencyKey = idempotencyKey,
                    configuration = body.toDomain(),
                ).value
        return ResponseEntity
            .created(URI.create("/sessions/${session.sessionId.value}"))
            .eTag(etagOf(session.version))
            .cacheControl(CacheControl.noStore())
            .body(session.toDto())
    }

    /**
     * Publishes a draft session (`DRAFT -> PROVISIONING`). Requires `Idempotency-Key` and `If-Match`;
     * returns `202 Accepted` while inventory provisioning proceeds asynchronously.
     */
    @PostMapping("/sessions/{sessionId}/publication", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun publishSession(
        @PathVariable sessionId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @RequestHeader(name = HttpHeaders.IF_MATCH, required = false) ifMatch: String?,
        principal: Principal?,
    ): ResponseEntity<SessionResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val expectedVersion = HttpPreconditions.expectedVersion(ifMatch)

        val session =
            sessionPublicationService
                .publishSession(
                    caller = callerOf(principal),
                    sessionId = parseSessionId(sessionId),
                    rawIdempotencyKey = idempotencyKey,
                    expectedVersion = expectedVersion,
                    // Kept with the outbox task, so the background provisioning is traced to this request
                    correlationId = CorrelationIdFilter.currentRequestId(),
                ).value

        // Both the first execution and a replay answer 202: the replay returns the recorded outcome
        return ResponseEntity
            .status(HttpStatus.ACCEPTED)
            .location(URI.create("/sessions/${session.sessionId.value}"))
            .eTag(etagOf(session.version))
            .cacheControl(CacheControl.noStore())
            .body(session.toDto())
    }

    private fun parseSessionId(raw: String) = parseParameter("sessionId") { SessionId(raw) }

    private companion object {
        /** Freshness of a public session: its published configuration is immutable, like an event's details. */
        val SESSION_MAX_AGE: Duration = Duration.ofSeconds(60)
    }
}
