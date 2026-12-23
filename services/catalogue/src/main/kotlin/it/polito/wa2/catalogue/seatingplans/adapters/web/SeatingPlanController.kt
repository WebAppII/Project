package it.polito.wa2.catalogue.seatingplans.adapters.web

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions
import it.polito.wa2.catalogue.common.adapters.web.HttpPreconditions.etagOf
import it.polito.wa2.catalogue.common.adapters.web.Pagination
import it.polito.wa2.catalogue.common.adapters.web.callerOf
import it.polito.wa2.catalogue.common.adapters.web.parseParameter
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.application.SeatingPlanCommandService
import it.polito.wa2.catalogue.seatingplans.application.SeatingPlanQueryService
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import jakarta.validation.Valid
import jakarta.validation.constraints.NotBlank
import jakarta.validation.constraints.NotEmpty
import java.net.URI
import java.security.Principal
import org.springframework.http.CacheControl
import org.springframework.http.HttpHeaders
import org.springframework.http.HttpStatus
import org.springframework.http.MediaType
import org.springframework.http.ResponseEntity
import org.springframework.web.bind.annotation.GetMapping
import org.springframework.web.bind.annotation.PathVariable
import org.springframework.web.bind.annotation.PostMapping
import org.springframework.web.bind.annotation.RequestBody
import org.springframework.web.bind.annotation.RequestHeader
import org.springframework.web.bind.annotation.RequestParam
import org.springframework.web.bind.annotation.RestController

/** A numbered seat (`Seat`), used both in requests and in responses. */
data class SeatDto(
    @field:NotBlank
    val seatId: String,
    @field:NotBlank
    val sector: String,
    @field:NotBlank
    val row: String,
    @field:NotBlank
    val number: String,
)

/** Request body of `POST /venues/{venueId}/seating-plans` (`SeatingPlanCreateRequest`). */
data class SeatingPlanCreateRequestDto(
    @field:NotBlank
    val name: String,
    @field:NotEmpty @field:Valid
    val seats: List<SeatDto>,
)

/** API representation of a seating plan (`SeatingPlan`). */
data class SeatingPlanResponseDto(
    val planId: String,
    val venueId: String,
    val version: Long,
    val name: String,
    val seats: List<SeatDto>,
)

fun SeatingPlan.toDto() =
    SeatingPlanResponseDto(
        planId = planId.value,
        venueId = venueId.value,
        version = version,
        name = name,
        seats = seats.map { SeatDto(it.seatId.value, it.sector, it.row, it.number) },
    )

/**
 * A page of the seating plans of a venue (`SeatingPlanPage`): [nextCursor] is `null` on the last page, and
 * [limit] is the page size actually applied after clamping.
 */
data class SeatingPlanPageResponseDto(
    val items: List<SeatingPlanResponseDto>,
    val nextCursor: String?,
    val limit: Int,
)

/** Opaque cursor of the last plan of a page: its version, the sort key of the plans of a venue. */
fun seatingPlanCursorOf(version: Long): String = Pagination.encodeCursor(version.toString())

/** Inverse of [seatingPlanCursorOf]; `null` for the first page, a 422 for a cursor this service did not issue. */
fun seatingPlanPageKeyOf(cursor: String?): Long? =
    Pagination.decodeCursor(cursor, size = 1) { (version) ->
        version.toLong().also { require(it >= 1) { "a plan version is at least 1" } }
    }

/**
 * REST controller for browsing and creating seating plans.
 */
@RestController
class SeatingPlanController(
    private val seatingPlanQueryService: SeatingPlanQueryService,
    private val seatingPlanCommandService: SeatingPlanCommandService,
) {
    /**
     * Lists the seating plans of an existing venue with their seats, ordered by `version`, one keyset page at a
     * time (L11, L18); a venue without plans is a page without items and a missing venue a 404. Public: no token
     * is needed.
     */
    @GetMapping("/venues/{venueId}/seating-plans", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun listSeatingPlans(
        @PathVariable venueId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestParam(name = "cursor", required = false) cursor: String?,
        @RequestParam(name = "limit", required = false) limit: Long?,
    ): SeatingPlanPageResponseDto {
        ApiHeaders.validateVersion(apiVersion)
        val pageSize = Pagination.limit(limit)
        val page =
            seatingPlanQueryService.listSeatingPlans(
                venueId = parseParameter("venueId") { VenueId(venueId) },
                afterVersion = seatingPlanPageKeyOf(cursor),
                limit = pageSize,
            )
        return SeatingPlanPageResponseDto(
            items = page.items.map { it.toDto() },
            nextCursor = page.nextKey?.let(::seatingPlanCursorOf),
            limit = pageSize,
        )
    }

    /**
     * Returns a seating plan with its numbered seats and a strong ETag on its version; a matching
     * `If-None-Match` answers 304 without a body and a missing plan is a 404. Public: no token is needed.
     * Seat availability belongs to Inventory & Orders. Plans are immutable, but the response is revalidated
     * on every use (`no-cache`) like the venue it belongs to.
     */
    @GetMapping("/seating-plans/{planId}", produces = [MediaType.APPLICATION_JSON_VALUE])
    fun getSeatingPlan(
        @PathVariable planId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = HttpHeaders.IF_NONE_MATCH, required = false) ifNoneMatch: String?,
    ): ResponseEntity<SeatingPlanResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val plan = seatingPlanQueryService.getSeatingPlan(parseParameter("planId") { PlanId(planId) })
        val etagValue = etagOf(plan.version)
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
            .body(plan.toDto())
    }

    /**
     * Creates an immutable seating plan for the venue, with the next version of that venue.
     * Only the venue owner or an administrator may do it.
     * Requires `Idempotency-Key`; a retry of a completed identical request returns the stored `201` response.
     */
    @PostMapping(
        "/venues/{venueId}/seating-plans",
        consumes = [MediaType.APPLICATION_JSON_VALUE],
        produces = [MediaType.APPLICATION_JSON_VALUE],
    )
    fun createSeatingPlan(
        @PathVariable venueId: String,
        @RequestHeader(name = ApiHeaders.X_API_VERSION, required = false) apiVersion: String?,
        @RequestHeader(name = ApiHeaders.IDEMPOTENCY_KEY, required = false) idempotencyKey: String?,
        @Valid @RequestBody body: SeatingPlanCreateRequestDto,
        principal: Principal?,
    ): ResponseEntity<SeatingPlanResponseDto> {
        ApiHeaders.validateVersion(apiVersion)
        val plan =
            seatingPlanCommandService
                .createSeatingPlan(
                    caller = callerOf(principal),
                    venueId = parseParameter("venueId") { VenueId(venueId) },
                    rawIdempotencyKey = idempotencyKey,
                    name = body.name,
                    seats = body.seats.map { PlanSeat(SeatId(it.seatId), it.sector, it.row, it.number) },
                ).value
        return ResponseEntity
            .created(URI.create("/seating-plans/${plan.planId.value}"))
            .eTag(etagOf(plan.version))
            .cacheControl(CacheControl.noStore())
            .body(plan.toDto())
    }

}
