package it.polito.wa2.catalogue.events.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.common.adapters.web.callerOf
import it.polito.wa2.catalogue.common.adapters.web.parseEnum
import it.polito.wa2.catalogue.common.adapters.web.parseParameter
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.events.application.EventCommandService
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import jakarta.validation.Valid
import jakarta.validation.constraints.NotBlank
import jakarta.validation.constraints.Pattern
import org.springframework.http.CacheControl
import org.springframework.http.HttpHeaders
import org.springframework.http.MediaType
import org.springframework.http.ResponseEntity
import org.springframework.web.bind.annotation.PathVariable
import org.springframework.web.bind.annotation.PostMapping
import org.springframework.web.bind.annotation.PutMapping
import org.springframework.web.bind.annotation.RequestBody
import org.springframework.web.bind.annotation.RequestHeader
import org.springframework.web.bind.annotation.RestController
import java.net.URI
import java.security.Principal

/**
 * Request body of `POST /events` (`EventWriteRequest`).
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
 * REST controller for creating and replacing events.
 */
@RestController
class EventController(
    private val eventCommandService: EventCommandService,
) {
    /**
     * Creates an event owned by the caller. Requires `Idempotency-Key`; a retry of a completed identical
     * request returns the stored `201` response.
     */
    @PostMapping("/events", consumes = [MediaType.APPLICATION_JSON_VALUE], produces = [MediaType.APPLICATION_JSON_VALUE])
    fun createEvent(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @Valid @RequestBody body: EventWriteRequestDto,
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
}
