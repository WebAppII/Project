package it.polito.wa2.catalogue.domain

import it.polito.wa2.catalogue.domain.common.DomainValidationException
import it.polito.wa2.catalogue.domain.common.Page
import it.polito.wa2.catalogue.domain.common.ResourceNotFoundException
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlanNotFoundException
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.Money
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.PriceTier
import it.polito.wa2.catalogue.domain.sessions.SeatPrice
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.VenueNotFoundException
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
        val money = Money.parseEur(amount)

        assertEquals(BigDecimal(amount), money.amount)
        assertEquals(amount, money.formattedAmount())
    }

    @ParameterizedTest(name = "''{0}''")
    @ValueSource(strings = ["", "01.00", "1.0", "1.000", "-1.00", "1,00", "1.00x"])
    fun `an amount that is not a decimal with two digits is refused`(amount: String) {
        assertFailsWith<DomainValidationException> { Money.parseEur(amount) }
    }

    @Test
    fun `money cannot be negative`() {
        assertFailsWith<DomainValidationException> { Money(BigDecimal("-0.01")) }
    }

    @Test
    fun `money is in euros only`() {
        assertFailsWith<DomainValidationException> { Money(BigDecimal("1.00"), "USD") }
    }

    @Test
    fun `an amount with more than two decimals cannot be formatted without rounding`() {
        assertFailsWith<ArithmeticException> { Money(BigDecimal("1.001")).formattedAmount() }
    }

    @ParameterizedTest(name = "{0}")
    @MethodSource("pricingWithABlankField")
    fun `price tiers and seat prices need every identifier and name`(pricing: () -> Any) {
        assertFailsWith<DomainValidationException> { pricing() }
    }

    // ---------------------------------------------------------------- identifiers

    @ParameterizedTest(name = "{0}")
    @MethodSource("blankIdentifiers")
    fun `an identifier cannot be blank`(identifier: () -> Any) {
        assertFailsWith<IllegalArgumentException> { identifier() }
    }

    // ---------------------------------------------------------------- pages

    @ParameterizedTest(name = "{0}")
    @MethodSource("lookaheads")
    fun `a page keeps the key of its last row only when the lookahead row exists`(rows: List<String>, expected: Page<String, String>) {
        assertEquals(expected, Page.fromLookahead<String, String>(rows, 2) { it })
    }

    // ---------------------------------------------------------------- failures

    @ParameterizedTest(name = "{1}")
    @MethodSource("notFoundFailures")
    fun `a not-found failure names its resource and identifier`(failure: ResourceNotFoundException, resource: String, id: String) {
        assertEquals(resource, failure.resource)
        assertTrue(failure.message.orEmpty().contains(id))
    }

    companion object {
        @JvmStatic
        fun pricingWithABlankField(): List<Arguments> = listOf(
            arguments(named("a tier without id", { PriceTier("", "Standard", Money.parseEur("1.00")) })),
            arguments(named("a tier without name", { PriceTier("tier", " ", Money.parseEur("1.00")) })),
            arguments(named("a seat price without seat", { SeatPrice("", "tier") })),
            arguments(named("a seat price without tier", { SeatPrice("seat", "") }))
        )

        @JvmStatic
        fun blankIdentifiers(): List<Arguments> = listOf(
            arguments(named("session", { SessionId(" ") })),
            arguments(named("event", { EventId("") })),
            arguments(named("organiser", { OrganiserId("") })),
            arguments(named("venue", { VenueId("") })),
            arguments(named("plan", { PlanId("") }))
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
