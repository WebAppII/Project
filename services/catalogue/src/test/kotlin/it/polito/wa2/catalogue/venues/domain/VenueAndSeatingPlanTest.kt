package it.polito.wa2.catalogue.venues.domain

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.organiserId
import it.polito.wa2.catalogue.common.domain.plan
import it.polito.wa2.catalogue.common.domain.planId
import it.polito.wa2.catalogue.common.domain.seat
import it.polito.wa2.catalogue.common.domain.venue
import it.polito.wa2.catalogue.common.domain.venueId
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import org.junit.jupiter.api.Named.named
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.Arguments
import org.junit.jupiter.params.provider.Arguments.arguments
import org.junit.jupiter.params.provider.CsvSource
import org.junit.jupiter.params.provider.MethodSource

/** Venues and their immutable seating plans. */
class VenueAndSeatingPlanTest {

    @ParameterizedTest(name = "name=''{0}'', address=''{1}'', zone=''{2}''")
    @CsvSource(
        "'',   Turin, Europe/Rome",
        "Hall, ' ',   Europe/Rome",
        "Hall, Turin, +02:00",
        "Hall, Turin, No/Such_Zone"
    )
    fun `a venue needs a name, an address and a region time zone`(name: String, address: String, zone: String) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { VenueDetails(name, address, zone) }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    @Test
    fun `a venue version is at least 1`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Venue(venueId, organiserId, venue.details, 0) }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest)
    }

    @Test
    fun `replacing the details of a venue keeps its identity and version`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val changed = venue.replaceDetails(VenueDetails("New Hall", "Milan", "Europe/Rome"))

        // Assert
        assertEquals("New Hall", changed.details.name)
        assertEquals(venueId, changed.venueId)
        assertEquals(1, changed.version)
        assertEquals("Europe/Rome", changed.zoneId.id)
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("invalidPlans")
    fun `an invalid seating plan is refused`(name: String, seats: List<PlanSeat>) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { SeatingPlan.create(planId, venueId, 1, name, seats) }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    @Test
    fun `a seating plan version is at least 1`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { SeatingPlan(planId, venueId, 0, "Main", listOf(seat)) }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest)
    }

    @ParameterizedTest(name = "a seat without {0}")
    @MethodSource("seatsWithABlankField")
    fun `a seat needs every field of its location`(seatWithBlank: () -> PlanSeat) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { seatWithBlank() }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    companion object {
        @JvmStatic
        fun invalidPlans(): List<Arguments> = listOf(
            arguments(named("a blank name", " "), listOf(seat)),
            arguments(named("no seats", "Main"), emptyList<PlanSeat>()),
            arguments(named("the same seat id twice", "Main"), listOf(seat, seat.copy(number = "2"))),
            arguments(named("the same location twice", "Main"), listOf(seat, seat.copy(seatId = SeatId("seat-2"))))
        )

        @JvmStatic
        fun seatsWithABlankField(): List<Arguments> = listOf(
            arguments(named("a sector", { PlanSeat(SeatId("s"), " ", "A", "1") })),
            arguments(named("a row", { PlanSeat(SeatId("s"), "Main", "", "1") })),
            arguments(named("a number", { PlanSeat(SeatId("s"), "Main", "A", "") }))
        )
    }
}
