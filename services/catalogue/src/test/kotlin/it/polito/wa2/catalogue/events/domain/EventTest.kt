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

    private val draft = Event.create(eventId, organiserId, details(DRAFT))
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
        assertEquals(allowed, from.canMoveTo(to))
    }

    @ParameterizedTest(name = "{0}")
    @CsvSource("DRAFT", "PUBLISHED")
    fun `a new event starts at version 1`(state: EventPublicationState) {
        assertEquals(1, Event.create(eventId, organiserId, details(state)).version)
    }

    @Test
    fun `an event cannot be created already archived`() {
        assertFailsWith<DomainValidationException> { Event.create(eventId, organiserId, details(ARCHIVED)) }
    }

    @Test
    fun `an event needs a title`() {
        assertFailsWith<DomainValidationException> { details(DRAFT, title = " ") }
    }

    @Test
    fun `an event version is at least 1`() {
        assertFailsWith<IllegalArgumentException> { Event(eventId, organiserId, details(DRAFT), 0) }
    }

    @Test
    fun `replacing the details with the same ones returns the same event`() {
        assertSame(draft, draft.replaceDetails(draft.details))
    }

    @Test
    fun `a draft event can be published`() {
        assertEquals(PUBLISHED, published.details.publicationState)
    }

    @Test
    fun `a published event cannot go back to draft`() {
        assertFailsWith<InvalidEventStateTransitionException> { published.replaceDetails(details(DRAFT)) }
    }

    @Test
    fun `an archived event accepts its own details unchanged`() {
        assertSame(archived, archived.replaceDetails(archived.details))
    }

    @Test
    fun `an archived event cannot be changed`() {
        assertFailsWith<EventArchivedException> { archived.replaceDetails(details(ARCHIVED, title = "Changed")) }
    }
}
