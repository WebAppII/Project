package it.polito.wa2.catalogue.adapters.inbound.web.events

import it.polito.wa2.catalogue.adapters.inbound.web.common.ApiHeaders
import it.polito.wa2.catalogue.adapters.inbound.web.common.HttpPreconditions
import it.polito.wa2.catalogue.adapters.inbound.web.common.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.adapters.inbound.web.common.PageResponseDto
import it.polito.wa2.catalogue.adapters.inbound.web.common.Pagination
import it.polito.wa2.catalogue.adapters.inbound.web.common.callerOf
import it.polito.wa2.catalogue.adapters.inbound.web.common.optionalCallerOf
import it.polito.wa2.catalogue.adapters.inbound.web.common.parseEnum
import it.polito.wa2.catalogue.adapters.inbound.web.common.parseParameter
import it.polito.wa2.catalogue.application.events.EventCommandService
import it.polito.wa2.catalogue.application.events.EventQueryService
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.EventId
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

/** Request body of `POST /events` and `PUT /events/{eventId}` (`EventWriteRequest`). */
data class EventWriteRequestDto(
    @field:NotBlank
    val title: String,
    val description: String,
    @field:Pattern(regexp = "DRAFT|PUBLISHED|ARCHIVED", message = "must be one of DRAFT, PUBLISHED, ARCHIVED")
    val publicationState: String
) {
    fun toDomain() = EventDetails(
        title = title,
        description = description,
        publicationState = parseEnum<EventPublicationState>("publicationState", publicationState)
    )
}

/** API representation of an event (`Event`). */
data class EventResponseDto(
    val eventId: String,
    val organiserId: String,
    val title: String,
    val description: String,
    val publicationState: String,
    val version: Long
)

fun Event.toDto() = EventResponseDto(
    eventId = eventId.value,
    organiserId = organiserId.value,
    title = details.title,
    description = details.description,
    publicationState = details.publicationState.name,
    version = version
)

/**
 * REST controller for the event catalogue and for event management and publication.
 */
@RestController
class EventController(
    private val eventCommandService: EventCommandService,
    private val eventQueryService: EventQueryService
) {

    /**
     * Lists the `PUBLISHED` events in event id order, one keyset page at a time. Public: the catalogue
     * changes rarely, so shared caches may keep a page for [PUBLIC_MAX_AGE].
     */
    @GetMapping("/events", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun listEvents(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestParam(name = "cursor", required = false) cursor: String?,
        @RequestParam(name = "limit", required = false) limit: String?
    ): ResponseEntity<PageResponseDto<EventResponseDto>> {
        ApiHeaders.validateVersion(apiVersion)
        val pageLimit = Pagination.limit(limit)
        val after = Pagination.decodeCursor(cursor, EVENT_CURSOR, arity = 1) { (id) -> EventId(id) }
        val page = eventQueryService.listPublishedEvents(after, pageLimit)
        return ResponseEntity
            .ok()
            .cacheControl(CacheControl.maxAge(PUBLIC_MAX_AGE).cachePublic())
            .body(
                PageResponseDto(
                    items = page.items.map { it.toDto() },
                    nextCursor = page.nextKey?.let { Pagination.encodeCursor(EVENT_CURSOR, it.value) },
                    limit = pageLimit
                )
            )
    }

    /**
     * Returns an event. A `PUBLISHED` event is public and cacheable; an event in another state is visible
     * only to its organiser, with `no-store`, and is a 404 for everyone else. Supports `If-None-Match`.
     */
    @GetMapping("/events/{eventId}", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun getEvent(
        @PathVariable eventId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_NONE_MATCH, required = false) ifNoneMatch: String?,
        principal: Principal?
    ): ResponseEntity<EventResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val event = eventQueryService.getVisibleEvent(
            eventId = parseParameter("eventId") { EventId(eventId) },
            caller = optionalCallerOf(principal)
        )
        val etag = etagOf(event.version)
        val cacheControl = if (event.details.publicationState == EventPublicationState.PUBLISHED) {
            CacheControl.maxAge(PUBLIC_MAX_AGE).cachePublic()
        } else {
            CacheControl.noStore()
        }
        if (HttpPreconditions.matchesIfNoneMatch(ifNoneMatch, etag)) {
            return ResponseEntity.status(HttpStatus.NOT_MODIFIED).eTag(etag).cacheControl(cacheControl).build()
        }
        return ResponseEntity.ok().eTag(etag).cacheControl(cacheControl).body(event.toDto())
    }

    /**
     * Creates an event owned by the caller. Requires `Idempotency-Key`; a retry of a completed identical
     * request returns the stored `201` response.
     */
    @PostMapping("/events", consumes = [MediaType.APPLICATION_JSON_VALUE], produces = [MediaType.APPLICATION_JSON_VALUE])
    fun createEvent(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @Valid @RequestBody body: EventWriteRequestDto,
        principal: Principal?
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
     * Replaces the details and publication state of an event. Requires `If-Match` with the current ETag.
     * Setting `publicationState` to `PUBLISHED` is what allows the event's sessions to be published.
     * Only the event owner or an administrator may replace it.
     */
    @PutMapping(
        "/events/{eventId}",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE]
    )
    fun replaceEvent(
        @PathVariable eventId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_MATCH, required = false) ifMatch: String?,
        @Valid @RequestBody body: EventWriteRequestDto,
        principal: Principal?
    ): ResponseEntity<EventResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val expectedVersion = HttpPreconditions.expectedVersion(ifMatch)
        val event = eventCommandService.replaceEvent(
            caller = callerOf(principal),
            eventId = parseParameter("eventId") { EventId(eventId) },
            expectedVersion = expectedVersion,
            details = body.toDomain()
        )
        return ResponseEntity
            .ok()
            .eTag(etagOf(event.version))
            .cacheControl(CacheControl.noStore())
            .body(event.toDto())
    }

    private companion object {
        /** Tag of the cursors of `GET /events`; the cursor carries the last event id. */
        const val EVENT_CURSOR = "evt1"

        /** Freshness of public catalogue responses: event details can be cached for minutes (L11). */
        val PUBLIC_MAX_AGE: Duration = Duration.ofSeconds(60)
    }
}
