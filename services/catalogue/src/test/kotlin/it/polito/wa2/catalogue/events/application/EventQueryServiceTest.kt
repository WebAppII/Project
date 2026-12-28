package it.polito.wa2.catalogue.events.application

import it.polito.wa2.catalogue.common.application.administrator
import it.polito.wa2.catalogue.common.application.event
import it.polito.wa2.catalogue.common.application.eventId
import it.polito.wa2.catalogue.common.application.owner
import it.polito.wa2.catalogue.common.application.stranger
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever

/** Queries on events (L21 Part 02): the port is stubbed, the real visibility and paging logic runs. */
class EventQueryServiceTest {
    private val eventPort: EventPort = mock()
    private val service = EventQueryService(eventPort)

    private val published = event.copy(details = event.details.copy(publicationState = EventPublicationState.PUBLISHED))
    private val draft = event.copy(details = event.details.copy(publicationState = EventPublicationState.DRAFT))
    private val archived = event.copy(details = event.details.copy(publicationState = EventPublicationState.ARCHIVED))

    // ---------------------------------------------------------------- listing

    @Test
    fun `one row more than the limit is fetched and signals the next page`() {
        // Arrange
        val second = published.copy(eventId = EventId("event-2"))
        whenever(eventPort.findPublishedAfter(null, 2)).thenReturn(listOf(published, second))

        // Act
        val page = service.listPublishedEvents(after = null, limit = 1)

        // Assert
        assertEquals(listOf(published), page.items)
        assertEquals(published.eventId, page.nextKey)
    }

    @Test
    fun `the last page has no next key`() {
        // Arrange
        whenever(eventPort.findPublishedAfter(eventId, 51)).thenReturn(listOf(published))

        // Act
        val page = service.listPublishedEvents(after = eventId, limit = 50)

        // Assert
        assertEquals(listOf(published), page.items)
        assertNull(page.nextKey)
    }

    // ---------------------------------------------------------------- visibility

    @Test
    fun `a published event is public to anyone`() {
        // Arrange
        whenever(eventPort.findById(eventId)).thenReturn(published)

        // Act
        val visible = service.getVisibleEvent(eventId, caller = null)

        // Assert
        assertEquals(published, visible.event)
        assertTrue(visible.isPublic)
    }

    @Test
    fun `a draft event is visible to its owner and an administrator but not public`() {
        // Arrange
        whenever(eventPort.findById(eventId)).thenReturn(draft)

        listOf(owner, administrator).forEach { caller ->

            // Act
            val visible = service.getVisibleEvent(eventId, caller)

            // Assert
            assertEquals(draft, visible.event)
            assertFalse(visible.isPublic)
        }
    }

    @Test
    fun `a non-public event does not exist for anonymous callers and other organisers`() {
        // Arrange (inline inputs or shared fixtures)

        listOf(draft, archived).forEach { hidden ->
            whenever(eventPort.findById(eventId)).thenReturn(hidden)

            // Act
            val actionUnderTest: () -> Unit = { service.getVisibleEvent(eventId, caller = null) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest)

            // Act
            val actionUnderTest2: () -> Unit = { service.getVisibleEvent(eventId, stranger) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest2)
        }
    }

    @Test
    fun `a missing event is reported as not found`() {
        // Arrange
        whenever(eventPort.findById(eventId)).thenReturn(null)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { service.getVisibleEvent(eventId, owner) }

        // Assert
        assertFailsWith<EventNotFoundException>(block = actionUnderTest)
    }
}
