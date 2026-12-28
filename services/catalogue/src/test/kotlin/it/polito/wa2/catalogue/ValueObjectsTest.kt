package it.polito.wa2.catalogue

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.Currency
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.ResourceNotFoundException
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.common.domain.plan
import it.polito.wa2.catalogue.common.domain.planId
import it.polito.wa2.catalogue.common.domain.seat
import it.polito.wa2.catalogue.common.domain.venue
import it.polito.wa2.catalogue.common.domain.venueId
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlanNotFoundException
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import java.math.BigDecimal
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import org.junit.jupiter.api.Named.named
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.Arguments
import org.junit.jupiter.params.provider.Arguments.arguments
import org.junit.jupiter.params.provider.CsvSource
import org.junit.jupiter.params.provider.MethodSource
import org.junit.jupiter.params.provider.ValueSource

/** Money, identifiers, pages and the not-found failures: small values with rules worth a table each (L21 slide 32). */
class ValueObjectsTest {

    // ---------------------------------------------------------------- money

    @ParameterizedTest(name = "{0} EUR")
    @CsvSource("12.00", "0.50", "0.00")
    fun `an amount with two decimals is parsed exactly and formatted back`(amount: String) {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val money = Money.parseEur(amount)

        // Assert
        assertEquals(BigDecimal(amount), money.amount)
        assertEquals(amount, money.formattedAmount())
    }

    @ParameterizedTest(name = "''{0}''")
    @ValueSource(strings = ["", "01.00", "1.0", "1.000", "-1.00", "1,00", "1.00x"])
    fun `an amount that is not a decimal with two digits is refused`(amount: String) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Money.parseEur(amount) }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    @Test
    fun `money cannot be negative`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Money(BigDecimal("-0.01")) }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    @Test
    fun `money is in euros only`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Money(BigDecimal("1.00"), Currency("USD")) }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    @Test
    fun `an amount with more than two decimals cannot be formatted without rounding`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Money(BigDecimal("1.001")).formattedAmount() }

        // Assert
        assertFailsWith<ArithmeticException>(block = actionUnderTest)
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("pricingWithABlankField")
    fun `price tiers and seat prices need every identifier and name`(pricing: () -> Any) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { pricing() }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)
    }

    // ---------------------------------------------------------------- identifiers

    @ParameterizedTest(name = "{0}")
    @MethodSource("blankIdentifiers")
    fun `an identifier cannot be blank`(identifier: () -> Any) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { identifier() }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest)
    }

    // ---------------------------------------------------------------- pages

    @ParameterizedTest(name = "{0}")
    @MethodSource("lookaheads")
    fun `a page keeps the key of its last row only when the lookahead row exists`(rows: List<String>, expected: Page<String, String>) {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = Page.fromLookahead<String, String>(rows, 2) { it }

        // Assert
        assertEquals(expected, actualValue)
    }

    // ---------------------------------------------------------------- failures

    @ParameterizedTest(name = "{1}")
    @MethodSource("notFoundFailures")
    fun `a not-found failure names its resource and identifier`(failure: ResourceNotFoundException, resource: String, id: String) {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = failure.resource

        // Assert
        assertEquals(resource, actualValue)
        assertTrue(failure.message.orEmpty().contains(id))
    }

    companion object {
        @JvmStatic
        fun pricingWithABlankField(): List<Arguments> = listOf(
            arguments(named("a tier without name", { PriceTier(PriceTierId("tier"), " ", Money.parseEur("1.00")) }))
        )

        @JvmStatic
        fun blankIdentifiers(): List<Arguments> = listOf(
            arguments(named("session", { SessionId(" ") })),
            arguments(named("event", { EventId("") })),
            arguments(named("organiser", { OrganiserId("") })),
            arguments(named("venue", { VenueId("") })),
            arguments(named("plan", { PlanId("") })),
            arguments(named("seat", { SeatId(" ") })),
            arguments(named("price tier", { PriceTierId("") }))
        )

        @JvmStatic
        fun lookaheads(): List<Arguments> = listOf(
            arguments(named("no rows", emptyList<String>()), Page<String, String>(emptyList(), null)),
            arguments(named("a full page and no more", listOf("one", "two")), Page(listOf("one", "two"), null)),
            arguments(named("a full page and one more", listOf("one", "two", "three")), Page(listOf("one", "two"), "two"))
        )

        @JvmStatic
        fun notFoundFailures(): List<Arguments> = listOf(
            arguments(VenueNotFoundException(venueId), "Venue", venueId.value),
            arguments(SeatingPlanNotFoundException(planId), "Seating plan", planId.value)
        )
    }
}
