package it.polito.wa2.catalogue.seatingplans.domain

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.domain.validate

/**
 * A seat in a seating plan, identified by [seatId] and located by [sector], [row], and [number].
 */
data class PlanSeat(
    val seatId: SeatId,
    val sector: String,
    val row: String,
    val number: String,
) {
    init {
        validate(sector.isNotBlank()) { "Seat '${seatId.value}' must have a non-blank sector" }
        validate(row.isNotBlank()) { "Seat '${seatId.value}' must have a non-blank row" }
        validate(number.isNotBlank()) { "Seat '${seatId.value}' must have a non-blank number" }
    }
}
