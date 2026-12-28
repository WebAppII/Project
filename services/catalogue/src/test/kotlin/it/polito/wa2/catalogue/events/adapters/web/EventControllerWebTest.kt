package it.polito.wa2.catalogue.events.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import com.jayway.jsonpath.JsonPath
import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.events.application.VisibleEvent
import java.util.Base64
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import kotlin.test.Test
import kotlin.test.assertFalse
import org.hamcrest.Matchers.containsInAnyOrder
import org.hamcrest.Matchers.nullValue
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.events.domain.InvalidEventStateTransitionException
import it.polito.wa2.catalogue.events.domain.NewEvent
import org.springframework.http.HttpHeaders
import org.springframework.http.MediaType
import org.springframework.test.web.servlet.get
import org.springframework.test.web.servlet.post
import org.springframework.test.web.servlet.put

/** `GET /events`, `GET /events/{eventId}`, `POST /events` and `PUT /events/{eventId}` through Spring MVC. */
class EventControllerWebTest : WebSliceTest() {

    private val validBody = """{"title": "Film", "description": "Description", "publicationState": "PUBLISHED"}"""

    /** Body of `POST /events`: no publication state, every event starts as a draft. */
    private val createBody = """{"title": "Film", "description": "Description"}"""

    private val newEvent = NewEvent("Film", "Description")

    private val draft = EVENT.copy(details = EVENT.details.copy(publicationState = EventPublicationState.DRAFT))

    // ---------------------------------------------------------------- listing

    @Test
    fun `the first page of events is public, uses the default limit and ends with a null cursor`() {
        // Arrange
        whenever(eventQueries.listPublishedEvents(null, 50)).thenReturn(Page(listOf(EVENT), null))

        // Act
        mvc.get("/events")

            // Assert
            .andExpect {
            status { isOk() }
            header { string(HttpHeaders.CACHE_CONTROL, "max-age=60, public") }
            jsonPath("$.items[0].eventId") { value("evt-1") }
            jsonPath("$.items[0].publicationState") { value("PUBLISHED") }
            jsonPath("$.nextCursor") { value(nullValue()) }
            jsonPath("$.limit") { value(50) }
        }
    }

    @Test
    fun `a limit above the maximum is reduced to 100`() {
        // Arrange
        whenever(eventQueries.listPublishedEvents(null, 100)).thenReturn(Page(emptyList(), null))

        // Act
        mvc.get("/events?limit=5000000000")

            // Assert
            .andExpect {
            status { isOk() }
            jsonPath("$.items.length()") { value(0) }
            jsonPath("$.limit") { value(100) }
        }
    }

    @Test
    fun `the cursor of a page of events leads to the key of the next one`() {
        // Arrange
        whenever(eventQueries.listPublishedEvents(null, 1)).thenReturn(Page(listOf(EVENT), EVENT.eventId))
        whenever(eventQueries.listPublishedEvents(EVENT.eventId, 1)).thenReturn(Page(emptyList(), null))

        // Act
        val cursor =
            JsonPath.read<String>(
                mvc.get("/events?limit=1")
                    .andExpect { status { isOk() } }
                    .andReturn().response.contentAsString,
                "$.nextCursor",
            )

        // Opaque: the event id is not readable in the cursor

        // Assert
        assertFalse("evt-1" in cursor, "cursor leaks its key: $cursor")
        mvc.get("/events?limit=1&cursor={cursor}", cursor).andExpect {
            status { isOk() }
            jsonPath("$.nextCursor") { value(nullValue()) }
        }
    }

    @Test
    fun `a limit of events below 1 is a validation failure naming the parameter`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/events?limit=0")

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.errors[0].field") { value("limit") }
        }
        verifyNoInteractions(eventQueries)
    }

    @Test
    fun `a limit of events that is not an integer is a malformed parameter`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/events?limit=ten")

            // Assert
            .andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("invalid_parameter") }
        }
        verifyNoInteractions(eventQueries)
    }

    @Test
    fun `an events cursor this service did not issue is a validation failure`() {
        // Arrange
        val blankId = Base64.getUrlEncoder().withoutPadding().encodeToString("v1|".toByteArray())
        val wrongVersion = Base64.getUrlEncoder().withoutPadding().encodeToString("v0|evt-1".toByteArray())

        // Act
        listOf("not a cursor!", blankId, wrongVersion, "").forEach { cursor ->
            mvc.get("/events?cursor={cursor}", cursor).andExpect {
                status { isUnprocessableEntity() }
                jsonPath("$.errors[0].field") { value("cursor") }
            }
        }

        // Assert
        verifyNoInteractions(eventQueries)
    }

    // ---------------------------------------------------------------- single event

    @Test
    fun `a published event is public and may be cached`() {
        // Arrange
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, null)).thenReturn(VisibleEvent(EVENT, isPublic = true))

        // Act
        mvc.get("/events/{eventId}", "evt-1")

            // Assert
            .andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"1\"")
                string(HttpHeaders.CACHE_CONTROL, "max-age=60, public")
            }
            jsonPath("$.eventId") { value("evt-1") }
            jsonPath("$.title") { value("Film") }
            jsonPath("$.publicationState") { value("PUBLISHED") }
        }
    }

    @Test
    fun `the owner reads a draft event that no cache may store`() {
        // Arrange
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, ORGANISER)).thenReturn(VisibleEvent(draft, isPublic = false))

        // Act
        mvc.get("/events/{eventId}", "evt-1") {
            asOrganiser()
        }

            // Assert
            .andExpect {
            status { isOk() }
            header { string(HttpHeaders.CACHE_CONTROL, "no-store") }
            jsonPath("$.publicationState") { value("DRAFT") }
        }
    }

    @Test
    fun `an event whose etag matches If-None-Match answers 304 without a body`() {
        // Arrange
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, null)).thenReturn(VisibleEvent(EVENT, isPublic = true))

        // Act
        mvc.get("/events/{eventId}", "evt-1") {
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }

            // Assert
            .andExpect {
            status { isNotModified() }
            header {
                string(HttpHeaders.ETAG, "\"1\"")
                string(HttpHeaders.CACHE_CONTROL, "max-age=60, public")
            }
            content { string("") }
        }
    }

    @Test
    fun `a 304 for a private event keeps no-store`() {
        // Arrange
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, ORGANISER)).thenReturn(VisibleEvent(draft, isPublic = false))

        // Act
        mvc.get("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }

            // Assert
            .andExpect {
            status { isNotModified() }
            header { string(HttpHeaders.CACHE_CONTROL, "no-store") }
        }
    }

    @Test
    fun `an event the caller cannot see answers 404 as a problem document`() {
        // Arrange
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, null)).thenThrow(EventNotFoundException(EVENT.eventId))

        // Act
        mvc.get("/events/{eventId}", "evt-1")

            // Assert
            .andExpect {
            status { isNotFound() }
            content { contentType("application/problem+json") }
            jsonPath("$.code") { value("event_not_found") }
            jsonPath("$.instance") { value("/events/evt-1") }
        }
    }

    @Test
    fun `an invalid bearer token on a public event is refused with 401`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/events/{eventId}", "evt-1") {
            bearer("not-a-valid-token")
        }

            // Assert
            .andExpect {
            status { isUnauthorized() }
            content { contentTypeCompatibleWith("application/problem+json") }
            jsonPath("$.status") { value(401) }
        }
        verifyNoInteractions(eventQueries)
    }

    // ---------------------------------------------------------------- creation

    @Test
    fun `creating an event answers 201 with its location, etag and representation`() {
        // Arrange
        whenever(eventCommands.createEvent(ORGANISER, IDEMPOTENCY_KEY, newEvent))
            .thenReturn(IdempotentResult(draft, replayed = false))

        // Act
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody(createBody)
        }

            // Assert
            .andExpect {
            status { isCreated() }
            header {
                string(HttpHeaders.LOCATION, "/events/evt-1")
                string(HttpHeaders.ETAG, "\"1\"")
                string(HttpHeaders.CACHE_CONTROL, "no-store")
            }
            jsonPath("$.eventId") { value("evt-1") }
            jsonPath("$.organiserId") { value("organiser-1") }
            jsonPath("$.title") { value("Film") }
            jsonPath("$.publicationState") { value("DRAFT") }
            jsonPath("$.version") { value(1) }
        }
    }

    @Test
    fun `the publication state is not accepted when creating an event`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody(validBody)
        }

            // Assert
            .andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("malformed_request") }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `an administrator token reaches the use case as an administrator caller`() {
        // Arrange
        whenever(eventCommands.createEvent(Caller("admin-1", true), IDEMPOTENCY_KEY, newEvent))
            .thenReturn(IdempotentResult(draft, replayed = false))

        // Act
        mvc.post("/events") {
            bearer(ADMIN_TOKEN)
            idempotencyKey()
            jsonBody(createBody)
        }

            // Assert
            .andExpect {
            status { isCreated() }
        }
    }

    @Test
    fun `invalid fields are all reported at once in the errors list`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody("""{"title": " ", "description": "Description", "publicationState": "LIVE"}""")
        }

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.errors[*].field") { value(containsInAnyOrder("title", "publicationState")) }
            jsonPath("$.errors[*].code") { value(containsInAnyOrder("required", "invalid_format")) }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `a blank title is refused when creating an event`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody("""{"title": " ", "description": "Description"}""")
        }

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[*].field") { value(containsInAnyOrder("title")) }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `an unsupported API version is rejected before reaching the use case`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            header("X-API-Version", "2.0")
            jsonBody(createBody)
        }

            // Assert
            .andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("unsupported_api_version") }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `a malformed API version is rejected as unsupported before reaching the use case`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/events") {
            header("X-API-Version", "abc")
        }

            // Assert
            .andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("unsupported_api_version") }
            jsonPath("$.detail") { value("Unsupported API version: 'abc'. Supported version is '1.0'") }
        }
        verifyNoInteractions(eventQueries)
    }

    // ---------------------------------------------------------------- replacement

    private val archivedBody = """{"title": "Film", "description": "Description", "publicationState": "ARCHIVED"}"""
    private val archived = EVENT.details.copy(publicationState = EventPublicationState.ARCHIVED)

    @Test
    fun `replacing an event passes the version of If-Match and answers 200 with the new etag`() {
        // Arrange
        whenever(eventCommands.replaceEvent(ORGANISER, EVENT.eventId, 1L, archived))
            .thenReturn(EVENT.copy(details = archived, version = 2))

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(archivedBody)
        }

            // Assert
            .andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"2\"")
                string(HttpHeaders.CACHE_CONTROL, "no-store")
            }
            jsonPath("$.publicationState") { value("ARCHIVED") }
            jsonPath("$.version") { value(2) }
        }
    }

    @Test
    fun `a publication move the state machine forbids answers 409`() {
        // Arrange
        val backToDraft = EVENT.details.copy(publicationState = EventPublicationState.DRAFT)
        whenever(eventCommands.replaceEvent(ORGANISER, EVENT.eventId, 1L, backToDraft))
            .thenThrow(InvalidEventStateTransitionException(EVENT.eventId, EventPublicationState.PUBLISHED, EventPublicationState.DRAFT))

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(validBody.replace("PUBLISHED", "DRAFT"))
        }

            // Assert
            .andExpect {
            status { isConflict() }
            jsonPath("$.code") { value("invalid_state_transition") }
        }
    }

    @Test
    fun `to another organiser a private event does not exist`() {
        // Arrange
        whenever(eventCommands.replaceEvent(ORGANISER, EVENT.eventId, 1L, archived))
            .thenThrow(EventNotFoundException(EVENT.eventId))

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(archivedBody)
        }

            // Assert
            .andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("event_not_found") }
        }
    }

    @Test
    fun `replacing an event with a weak If-Match answers 412 before reaching the use case`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "W/\"1\"")
            jsonBody(archivedBody)
        }

            // Assert
            .andExpect {
            status { isPreconditionFailed() }
            jsonPath("$.code") { value("precondition_failed") }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `replacing an event without If-Match answers 428`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            jsonBody(archivedBody)
        }

            // Assert
            .andExpect {
            status { isPreconditionRequired() }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `a replacement that is not JSON answers 415`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            contentType = MediaType.TEXT_PLAIN
            content = archivedBody
        }

            // Assert
            .andExpect {
            status { isUnsupportedMediaType() }
            content { contentType(MediaType.APPLICATION_PROBLEM_JSON) }
        }
        verifyNoInteractions(eventCommands)
    }
}
