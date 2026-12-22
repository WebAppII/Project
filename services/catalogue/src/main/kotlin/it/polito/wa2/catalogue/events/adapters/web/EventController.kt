package it.polito.wa2.catalogue.events.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.common.adapters.web.Pagination
import it.polito.wa2.catalogue.common.adapters.web.callerOf
import it.polito.wa2.catalogue.common.adapters.web.optionalCallerOf
import it.polito.wa2.catalogue.common.adapters.web.parseEnum
import it.polito.wa2.catalogue.common.adapters.web.parseParameter
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.events.application.EventCommandService
import it.polito.wa2.catalogue.events.application.EventQueryService
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.events.domain.NewEvent
import jakarta.validation.Valid
import jakarta.validation.constraints.NotBlank
import jakarta.validation.constraints.Pattern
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
import java.net.URI
import java.security.Principal
import java.time.Duration

/**
 * Request body of `POST /events` (`EventCreateRequest`). It has no publication state: every event starts as
 * `DRAFT`, and a body that still sends one is rejected as an unknown field (L12).
 */
data class EventCreateRequestDto(
    @field:NotBlank
    val title: String,
    val description: String,
) {
    fun toDomain() = NewEvent(title = title, description = description)
}

/**
 * Request body of `PUT /events/{eventId}` (`EventWriteRequest`): the editable details and the publication
 * state, whose moves the domain state machine checks.
 */
data class EventWriteRequestDto(
    @field:NotBlank
    val title: String,
    val description: String,
    @field:Pattern(regexp = "DRAFT|PUBLISHED|ARCHIVED", message = "must be one of DRAFT, PUBLISHED, ARCHIVED")
    val publicationState: String,
) {
    fun toDomain() =
        EventDetails(
            title = title,
            description = description,
            publicationState = parseEnum<EventPublicationState>("publicationState", publicationState),
        )
}

/** API representation of an event (`Event`). */
data class EventResponseDto(
    val eventId: String,
    val organiserId: String,
    val title: String,
    val description: String,
    val publicationState: String,
    val version: Long,
)

fun Event.toDto() =
    EventResponseDto(
        eventId = eventId.value,
        organiserId = organiserId.value,
        title = details.title,
        description = details.description,
        publicationState = details.publicationState.name,
        version = version,
    )

/**
 * A page of published events (`EventPage`): [nextCursor] is `null` on the last page, and [limit] is the
 * page size actually applied after clamping.
 */
data class EventPageResponseDto(
    val items: List<EventResponseDto>,
    val nextCursor: String?,
    val limit: Int,
)

/** Opaque cursor of the last event of a page: its id, which is the sort key of `GET /events`. */
fun EventId.toCursor(): String = Pagination.encodeCursor(value)

/** Inverse of [toCursor]; `null` for the first page, a 422 for a cursor this service did not issue. */
fun eventPageKeyOf(cursor: String?): EventId? =
    Pagination.decodeCursor(cursor, size = 1) { (eventId) -> EventId(eventId) }

/**
 * REST controller for browsing, creating and replacing events.
 */
@RestController
class EventController(
    private val eventQueryService: EventQueryService,
    private val eventCommandService: EventCommandService,
) {
    /**
     * Lists the `PUBLISHED` events ordered by `eventId`, one keyset page at a time (L11, L18). Public: the
     * page holds only public data, so it may be cached for [EVENT_MAX_AGE].
     */
    @GetMapping("/events", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun listEvents(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestParam(name = "cursor", required = false) cursor: String?,
        @RequestParam(name = "limit", required = false) limit: Long?,
    ): ResponseEntity<EventPageResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val pageSize = Pagination.limit(limit)
        val page = eventQueryService.listPublishedEvents(after = eventPageKeyOf(cursor), limit = pageSize)
        return ResponseEntity
            .ok()
            .cacheControl(CacheControl.maxAge(EVENT_MAX_AGE).cachePublic())
            .body(
                EventPageResponseDto(
                    items = page.items.map { it.toDto() },
                    nextCursor = page.nextKey?.toCursor(),
                    limit = pageSize,
                ),
            )
    }

    /**
     * Retrieves an event as visible to the caller: a `PUBLISHED` event to everyone, any other only to its
     * owner or an administrator (404 otherwise, so its existence is not revealed). Supports conditional GET
     * via `If-None-Match` / `ETag`. A public event may be cached for [EVENT_MAX_AGE]; any other uses `no-store`.
     */
    @GetMapping("/events/{eventId}", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun getEvent(
        @PathVariable eventId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_NONE_MATCH, required = false) ifNoneMatch: String?,
        principal: Principal?,
    ): ResponseEntity<EventResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val (event, isPublic) =
            eventQueryService.getVisibleEvent(
                parseParameter("eventId") { EventId(eventId) },
                optionalCallerOf(principal),
            )
        val etagValue = etagOf(event.version)
        val cacheControl =
            if (isPublic) {
                CacheControl.maxAge(EVENT_MAX_AGE).cachePublic()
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
            .body(event.toDto())
    }

    /**
     * Creates a `DRAFT` event owned by the caller; `PUT /events/{eventId}` publishes it. Requires
     * `Idempotency-Key`; a retry of a completed identical request returns the stored `201` response.
     */
    @PostMapping("/events", consumes = [MediaType.APPLICATION_JSON_VALUE], produces = [MediaType.APPLICATION_JSON_VALUE])
    fun createEvent(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @Valid @RequestBody body: EventCreateRequestDto,
        principal: Principal?,
    ): ResponseEntity<EventResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val event = eventCommandService.createEvent(callerOf(principal), idempotencyKey, body.toDomain()).value
        return ResponseEntity
            .created(URI.create("/events/${event.eventId.value}"))
            .eTag(etagOf(event.version))
            .cacheControl(CacheControl.noStore())
            .body(event.toDto())
    }

    /**
     * Replaces the details and publication state of an event (optimistic locking through `If-Match`, L19).
     * The publication state machine is enforced by the domain: a move it does not allow is a 409.
     * PUT is idempotent, so no `Idempotency-Key` is needed.
     */
    @PutMapping(
        "/events/{eventId}",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE],
    )
    fun replaceEvent(
        @PathVariable eventId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_MATCH, required = false) ifMatch: String?,
        @Valid @RequestBody body: EventWriteRequestDto,
        principal: Principal?,
    ): ResponseEntity<EventResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val event =
            eventCommandService.replaceEvent(
                caller = callerOf(principal),
                eventId = parseParameter("eventId") { EventId(eventId) },
                expectedVersion = HttpPreconditions.expectedVersion(ifMatch),
                details = body.toDomain(),
            )
        return ResponseEntity
            .ok()
            .eTag(etagOf(event.version))
            .cacheControl(CacheControl.noStore())
            .body(event.toDto())
    }

    private companion object {
        /** How long shared caches may keep a public event or page of events (L11: event details for minutes or less). */
        val EVENT_MAX_AGE: Duration = Duration.ofSeconds(60)
    }
}
