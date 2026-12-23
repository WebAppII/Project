package it.polito.wa2.catalogue.venues.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.common.adapters.web.Pagination
import it.polito.wa2.catalogue.common.adapters.web.callerOf
import it.polito.wa2.catalogue.common.adapters.web.parseParameter
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.application.VenueCommandService
import it.polito.wa2.catalogue.venues.application.VenueQueryService
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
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
import org.springframework.web.bind.annotation.RequestParam
import org.springframework.web.bind.annotation.RestController
import java.net.URI
import java.security.Principal

/**
 * Request body of `POST /venues` (`VenueWriteRequest`).
 */
data class VenueWriteRequestDto(
    @field:NotBlank
    val name: String,
    @field:NotBlank
    val address: String,
    @field:NotBlank
    val timeZone: String,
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
    val version: Long,
)

fun Venue.toDto() =
    VenueResponseDto(
        venueId = venueId.value,
        organiserId = organiserId.value,
        name = details.name,
        address = details.address,
        timeZone = details.timeZone,
        version = version,
    )

/**
 * A page of venues (`VenuePage`): [nextCursor] is `null` on the last page, and [limit] is the page size
 * actually applied after clamping.
 */
data class VenuePageResponseDto(
    val items: List<VenueResponseDto>,
    val nextCursor: String?,
    val limit: Int,
)

/** Opaque cursor of the last venue of a page: its id, which is the sort key of `GET /venues`. */
fun VenueId.toCursor(): String = Pagination.encodeCursor(value)

/** Inverse of [toCursor]; `null` for the first page, a 422 for a cursor this service did not issue. */
fun venuePageKeyOf(cursor: String?): VenueId? =
    Pagination.decodeCursor(cursor, size = 1) { (venueId) -> VenueId(venueId) }

/**
 * REST controller for browsing, creating and replacing venues.
 */
@RestController
class VenueController(
    private val venueQueryService: VenueQueryService,
    private val venueCommandService: VenueCommandService,
) {
    /**
     * Lists the venues ordered by `venueId`, one keyset page at a time (L11, L18); an empty catalogue is a page
     * without items. Public: no token is needed.
     */
    @GetMapping("/venues", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun listVenues(
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestParam(name = "cursor", required = false) cursor: String?,
        @RequestParam(name = "limit", required = false) limit: Long?,
    ): VenuePageResponseDto {
        ApiHeaders.validateVersion(apiVersion)
        val pageSize = Pagination.limit(limit)
        val page = venueQueryService.listVenues(after = venuePageKeyOf(cursor), limit = pageSize)
        return VenuePageResponseDto(
            items = page.items.map { it.toDto() },
            nextCursor = page.nextKey?.toCursor(),
            limit = pageSize,
        )
    }

    /**
     * Returns the public details of a venue, with a strong ETag on its version. A matching `If-None-Match`
     * answers 304 without a body. The response may be stored but is revalidated on every use (`no-cache`), so
     * a replacement through `PUT` is never served stale. A missing venue is a 404.
     */
    @GetMapping("/venues/{venueId}", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun getVenue(
        @PathVariable venueId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_NONE_MATCH, required = false) ifNoneMatch: String?,
    ): ResponseEntity<VenueResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val venue = venueQueryService.getVenue(parseParameter("venueId") { VenueId(venueId) })
        val etagValue = etagOf(venue.version)
        val cacheControl = CacheControl.noCache().cachePublic()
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
            .body(venue.toDto())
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
        principal: Principal?,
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
     * Replaces the editable details of a venue (optimistic locking through `If-Match`, L19). Sessions keep
     * the time zone they were created with. PUT is idempotent, so no `Idempotency-Key` is needed.
     */
    @PutMapping(
        "/venues/{venueId}",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE],
    )
    fun replaceVenue(
        @PathVariable venueId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_MATCH, required = false) ifMatch: String?,
        @Valid @RequestBody body: VenueWriteRequestDto,
        principal: Principal?,
    ): ResponseEntity<VenueResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val venue =
            venueCommandService.replaceVenue(
                caller = callerOf(principal),
                venueId = parseParameter("venueId") { VenueId(venueId) },
                expectedVersion = HttpPreconditions.expectedVersion(ifMatch),
                details = body.toDomain(),
            )
        return ResponseEntity
            .ok()
            .eTag(etagOf(venue.version))
            .cacheControl(CacheControl.noStore())
            .body(venue.toDto())
    }
}
