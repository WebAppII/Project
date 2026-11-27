package it.polito.wa2.catalogue.adapters.inbound.web.venues

import it.polito.wa2.catalogue.adapters.inbound.web.common.ApiHeaders
import it.polito.wa2.catalogue.adapters.inbound.web.common.HttpPreconditions
import it.polito.wa2.catalogue.adapters.inbound.web.common.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.adapters.inbound.web.common.callerOf
import it.polito.wa2.catalogue.adapters.inbound.web.common.parseParameter
import it.polito.wa2.catalogue.application.venues.VenueCommandService
import it.polito.wa2.catalogue.application.venues.VenueQueryService
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import jakarta.validation.Valid
import jakarta.validation.constraints.NotBlank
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
import org.springframework.web.bind.annotation.RestController
import java.net.URI
import java.security.Principal
import java.time.Duration

/** Request body of `POST /venues` and `PUT /venues/{venueId}` (`VenueWriteRequest`). */
data class VenueWriteRequestDto(
    @field:NotBlank
    val name: String,
    @field:NotBlank
    val address: String,
    @field:NotBlank
    val timeZone: String
) {
    fun toDomain() = VenueDetails(name = name, address = address, timeZone = timeZone)
}

/** API representation of a venue (`Venue`). */
data class VenueResponseDto(
    val venueId: String,
    val organiserId: String,
    val name: String,
    val address: String,
    val timeZone: String,
    val version: Long
)

fun Venue.toDto() = VenueResponseDto(
    venueId = venueId.value,
    organiserId = organiserId.value,
    name = details.name,
    address = details.address,
    timeZone = details.timeZone,
    version = version
)

/**
 * REST controller for browsing and managing venues.
 */
@RestController
class VenueController(
    private val venueCommandService: VenueCommandService,
    private val venueQueryService: VenueQueryService
) {

    /**
     * Lists all venues in venue id order. Public: venues change rarely, so shared caches may keep the list
     * for [PUBLIC_MAX_AGE].
     */
    @GetMapping("/venues", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun listVenues(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?
    ): ResponseEntity<List<VenueResponseDto>> {
        ApiHeaders.validateVersion(apiVersion)
        return ResponseEntity
            .ok()
            .cacheControl(CacheControl.maxAge(PUBLIC_MAX_AGE).cachePublic())
            .body(venueQueryService.listVenues().map { it.toDto() })
    }

    /** Returns the public details of a venue. Supports `If-None-Match`. */
    @GetMapping("/venues/{venueId}", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun getVenue(
        @PathVariable venueId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_NONE_MATCH, required = false) ifNoneMatch: String?
    ): ResponseEntity<VenueResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val venue = venueQueryService.getVenue(parseParameter("venueId") { VenueId(venueId) })
        val etag = etagOf(venue.version)
        val cacheControl = CacheControl.maxAge(PUBLIC_MAX_AGE).cachePublic()
        if (HttpPreconditions.matchesIfNoneMatch(ifNoneMatch, etag)) {
            return ResponseEntity.status(HttpStatus.NOT_MODIFIED).eTag(etag).cacheControl(cacheControl).build()
        }
        return ResponseEntity.ok().eTag(etag).cacheControl(cacheControl).body(venue.toDto())
    }

    /**
     * Creates a venue owned by the caller. Requires `Idempotency-Key`; a retry of a completed identical
     * request returns the stored `201` response.
     */
    @PostMapping("/venues", consumes = [MediaType.APPLICATION_JSON_VALUE], produces = [MediaType.APPLICATION_JSON_VALUE])
    fun createVenue(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @Valid @RequestBody body: VenueWriteRequestDto,
        principal: Principal?
    ): ResponseEntity<VenueResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val venue = venueCommandService.createVenue(callerOf(principal), idempotencyKey, body.toDomain()).value
        return ResponseEntity
            .created(URI.create("/venues/${venue.venueId.value}"))
            .eTag(etagOf(venue.version))
            .cacheControl(CacheControl.noStore())
            .body(venue.toDto())
    }

    /**
     * Replaces the editable details of a venue. Requires `If-Match` with the current ETag.
     * Only the venue owner or an administrator may replace it.
     * Published sessions keep the time zone snapshot taken when they were configured.
     */
    @PutMapping(
        "/venues/{venueId}",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE]
    )
    fun replaceVenue(
        @PathVariable venueId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_MATCH, required = false) ifMatch: String?,
        @Valid @RequestBody body: VenueWriteRequestDto,
        principal: Principal?
    ): ResponseEntity<VenueResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val expectedVersion = HttpPreconditions.expectedVersion(ifMatch)
        val venue = venueCommandService.replaceVenue(
            caller = callerOf(principal),
            venueId = parseParameter("venueId") { VenueId(venueId) },
            expectedVersion = expectedVersion,
            details = body.toDomain()
        )
        return ResponseEntity
            .ok()
            .eTag(etagOf(venue.version))
            .cacheControl(CacheControl.noStore())
            .body(venue.toDto())
    }

    private companion object {
        /** Freshness of public catalogue responses (L11). */
        val PUBLIC_MAX_AGE: Duration = Duration.ofSeconds(60)
    }
}
