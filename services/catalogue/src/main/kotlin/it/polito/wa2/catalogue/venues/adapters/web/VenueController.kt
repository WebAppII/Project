package it.polito.wa2.catalogue.venues.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.common.adapters.web.callerOf
import it.polito.wa2.catalogue.common.adapters.web.parseParameter
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.venues.application.VenueCommandService
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import jakarta.validation.Valid
import jakarta.validation.constraints.NotBlank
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
 * REST controller for creating and replacing venues.
 */
@RestController
class VenueController(
    private val venueCommandService: VenueCommandService,
) {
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
