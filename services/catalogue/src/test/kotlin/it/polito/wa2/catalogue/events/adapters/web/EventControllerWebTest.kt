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
        whenever(eventQueries.listPublishedEvents(null, 50)).thenReturn(Page(listOf(EVENT), null))

        mvc.get("/events").andExpect {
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
        whenever(eventQueries.listPublishedEvents(null, 100)).thenReturn(Page(emptyList(), null))

        mvc.get("/events?limit=5000000000").andExpect {
            status { isOk() }
            jsonPath("$.items.length()") { value(0) }
            jsonPath("$.limit") { value(100) }
        }
    }

    @Test
    fun `the cursor of a page of events leads to the key of the next one`() {
        whenever(eventQueries.listPublishedEvents(null, 1)).thenReturn(Page(listOf(EVENT), EVENT.eventId))
        whenever(eventQueries.listPublishedEvents(EVENT.eventId, 1)).thenReturn(Page(emptyList(), null))

        val cursor =
            JsonPath.read<String>(
                mvc.get("/events?limit=1")
                    .andExpect { status { isOk() } }
                    .andReturn().response.contentAsString,
                "$.nextCursor",
            )

        // Opaque: the event id is not readable in the cursor
        assertFalse("evt-1" in cursor, "cursor leaks its key: $cursor")
        mvc.get("/events?limit=1&cursor={cursor}", cursor).andExpect {
            status { isOk() }
            jsonPath("$.nextCursor") { value(nullValue()) }
        }
    }

    @Test
    fun `a limit of events below 1 is a validation failure naming the parameter`() {
        mvc.get("/events?limit=0").andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.errors[0].field") { value("limit") }
        }
        verifyNoInteractions(eventQueries)
    }

    @Test
    fun `a limit of events that is not an integer is a malformed parameter`() {
        mvc.get("/events?limit=ten").andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("invalid_parameter") }
        }
        verifyNoInteractions(eventQueries)
    }

    @Test
    fun `an events cursor this service did not issue is a validation failure`() {
        val blankId = Base64.getUrlEncoder().withoutPadding().encodeToString("v1|".toByteArray())
        val wrongVersion = Base64.getUrlEncoder().withoutPadding().encodeToString("v0|evt-1".toByteArray())

        listOf("not a cursor!", blankId, wrongVersion, "").forEach { cursor ->
            mvc.get("/events?cursor={cursor}", cursor).andExpect {
                status { isUnprocessableEntity() }
                jsonPath("$.errors[0].field") { value("cursor") }
            }
        }
        verifyNoInteractions(eventQueries)
    }

    // ---------------------------------------------------------------- single event

    @Test
    fun `a published event is public and may be cached`() {
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, null)).thenReturn(VisibleEvent(EVENT, isPublic = true))

        mvc.get("/events/{eventId}", "evt-1").andExpect {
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
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, ORGANISER)).thenReturn(VisibleEvent(draft, isPublic = false))

        mvc.get("/events/{eventId}", "evt-1") {
            asOrganiser()
        }.andExpect {
            status { isOk() }
            header { string(HttpHeaders.CACHE_CONTROL, "no-store") }
            jsonPath("$.publicationState") { value("DRAFT") }
        }
    }

    @Test
    fun `an event whose etag matches If-None-Match answers 304 without a body`() {
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, null)).thenReturn(VisibleEvent(EVENT, isPublic = true))

        mvc.get("/events/{eventId}", "evt-1") {
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }.andExpect {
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
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, ORGANISER)).thenReturn(VisibleEvent(draft, isPublic = false))

        mvc.get("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }.andExpect {
            status { isNotModified() }
            header { string(HttpHeaders.CACHE_CONTROL, "no-store") }
        }
    }

    @Test
    fun `an event the caller cannot see answers 404 as a problem document`() {
        whenever(eventQueries.getVisibleEvent(EVENT.eventId, null)).thenThrow(EventNotFoundException(EVENT.eventId))

        mvc.get("/events/{eventId}", "evt-1").andExpect {
            status { isNotFound() }
            content { contentType("application/problem+json") }
            jsonPath("$.code") { value("event_not_found") }
            jsonPath("$.instance") { value("/events/evt-1") }
        }
    }

    @Test
    fun `an invalid bearer token on a public event is refused with 401`() {
        mvc.get("/events/{eventId}", "evt-1") {
            bearer("not-a-valid-token")
        }.andExpect {
            status { isUnauthorized() }
            content { contentTypeCompatibleWith("application/problem+json") }
            jsonPath("$.status") { value(401) }
        }
        verifyNoInteractions(eventQueries)
    }

    // ---------------------------------------------------------------- creation

    @Test
    fun `creating an event answers 201 with its location, etag and representation`() {
        whenever(eventCommands.createEvent(ORGANISER, IDEMPOTENCY_KEY, newEvent))
            .thenReturn(IdempotentResult(draft, replayed = false))

        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody(createBody)
        }.andExpect {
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
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody(validBody)
        }.andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("malformed_request") }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `an administrator token reaches the use case as an administrator caller`() {
        whenever(eventCommands.createEvent(Caller("admin-1", true), IDEMPOTENCY_KEY, newEvent))
            .thenReturn(IdempotentResult(draft, replayed = false))

        mvc.post("/events") {
            bearer(ADMIN_TOKEN)
            idempotencyKey()
            jsonBody(createBody)
        }.andExpect {
            status { isCreated() }
        }
    }

    @Test
    fun `invalid fields are all reported at once in the errors list`() {
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody("""{"title": " ", "description": "Description", "publicationState": "LIVE"}""")
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.errors[*].field") { value(containsInAnyOrder("title", "publicationState")) }
            jsonPath("$.errors[*].code") { value(containsInAnyOrder("required", "invalid_format")) }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `a blank title is refused when creating an event`() {
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody("""{"title": " ", "description": "Description"}""")
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[*].field") { value(containsInAnyOrder("title")) }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `an unsupported API version is rejected before reaching the use case`() {
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            header("X-API-Version", "2.0")
            jsonBody(createBody)
        }.andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("unsupported_api_version") }
        }
        verifyNoInteractions(eventCommands)
    }

    // ---------------------------------------------------------------- replacement

    private val archivedBody = """{"title": "Film", "description": "Description", "publicationState": "ARCHIVED"}"""
    private val archived = EVENT.details.copy(publicationState = EventPublicationState.ARCHIVED)

    @Test
    fun `replacing an event passes the version of If-Match and answers 200 with the new etag`() {
        whenever(eventCommands.replaceEvent(ORGANISER, EVENT.eventId, 1L, archived))
            .thenReturn(EVENT.copy(details = archived, version = 2))

        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(archivedBody)
        }.andExpect {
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
        val backToDraft = EVENT.details.copy(publicationState = EventPublicationState.DRAFT)
        whenever(eventCommands.replaceEvent(ORGANISER, EVENT.eventId, 1L, backToDraft))
            .thenThrow(InvalidEventStateTransitionException(EVENT.eventId, EventPublicationState.PUBLISHED, EventPublicationState.DRAFT))

        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(validBody.replace("PUBLISHED", "DRAFT"))
        }.andExpect {
            status { isConflict() }
            jsonPath("$.code") { value("invalid_state_transition") }
        }
    }

    @Test
    fun `to another organiser a private event does not exist`() {
        whenever(eventCommands.replaceEvent(ORGANISER, EVENT.eventId, 1L, archived))
            .thenThrow(EventNotFoundException(EVENT.eventId))

        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(archivedBody)
        }.andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("event_not_found") }
        }
    }

    @Test
    fun `replacing an event without If-Match answers 428`() {
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            jsonBody(archivedBody)
        }.andExpect {
            status { isPreconditionRequired() }
        }
        verifyNoInteractions(eventCommands)
    }

    @Test
    fun `a replacement that is not JSON answers 415`() {
        mvc.put("/events/{eventId}", "evt-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            contentType = MediaType.TEXT_PLAIN
            content = archivedBody
        }.andExpect {
            status { isUnsupportedMediaType() }
            content { contentType(MediaType.APPLICATION_PROBLEM_JSON) }
        }
        verifyNoInteractions(eventCommands)
    }
}
