package it.polito.wa2.catalogue.events.domain

import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.eventId
import it.polito.wa2.catalogue.common.domain.organiserId
import it.polito.wa2.catalogue.events.domain.EventPublicationState.ARCHIVED
import it.polito.wa2.catalogue.events.domain.EventPublicationState.DRAFT
import it.polito.wa2.catalogue.events.domain.EventPublicationState.PUBLISHED
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertSame
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.CsvSource

/** The publication lifecycle of an event: a one-way state machine (L15). */
class EventTest {

    private fun details(state: EventPublicationState, title: String = "Film") = EventDetails(title, "", state)

    private val draft = Event.create(eventId, organiserId, NewEvent("Film", ""))
    private val published = draft.replaceDetails(details(PUBLISHED))
    private val archived = published.replaceDetails(details(ARCHIVED))

    @ParameterizedTest(name = "{0} -> {1}: {2}")
    @CsvSource(
        "DRAFT,     DRAFT,     true",
        "DRAFT,     PUBLISHED, true",
        "DRAFT,     ARCHIVED,  true",
        "PUBLISHED, PUBLISHED, true",
        "PUBLISHED, ARCHIVED,  true",
        "PUBLISHED, DRAFT,     false",
        "ARCHIVED,  ARCHIVED,  true",
        "ARCHIVED,  PUBLISHED, false",
        "ARCHIVED,  DRAFT,     false"
    )
    fun `the publication state moves only forward`(from: EventPublicationState, to: EventPublicationState, allowed: Boolean) {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = from.canMoveTo(to)

        // Assert
        assertEquals(allowed, actualValue)
    }

    @Test
    fun `a new event starts as a draft at version 1`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val created = Event.create(eventId, organiserId, NewEvent("Film", "Description"))

        // Assert
        assertEquals(EventDetails("Film", "Description", DRAFT), created.details)
        assertEquals(1, created.version)
    }

    @Test
    fun `an event needs a title`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actionUnderTest: () -> Unit = { details(DRAFT, title = " ") }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest)

        // Act
        val actionUnderTest2: () -> Unit = { NewEvent(" ", "Description") }

        // Assert
        assertFailsWith<DomainValidationException>(block = actionUnderTest2)
    }

    @Test
    fun `an event version is at least 1`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { Event(eventId, organiserId, details(DRAFT), 0) }

        // Assert
        assertFailsWith<IllegalArgumentException>(block = actionUnderTest)
    }

    @Test
    fun `replacing the details with the same ones returns the same event`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = draft.replaceDetails(draft.details)

        // Assert
        assertSame(draft, actualValue)
    }

    @Test
    fun `a draft event can be published`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = published.details.publicationState

        // Assert
        assertEquals(PUBLISHED, actualValue)
    }

    @Test
    fun `a published event cannot go back to draft`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { published.replaceDetails(details(DRAFT)) }

        // Assert
        assertFailsWith<InvalidEventStateTransitionException>(block = actionUnderTest)
    }

    @Test
    fun `an archived event accepts its own details unchanged`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = archived.replaceDetails(archived.details)

        // Assert
        assertSame(archived, actualValue)
    }

    @Test
    fun `an archived event cannot be changed`() {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { archived.replaceDetails(details(ARCHIVED, title = "Changed")) }

        // Assert
        assertFailsWith<EventArchivedException>(block = actionUnderTest)
    }
}
