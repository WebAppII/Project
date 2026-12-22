package it.polito.wa2.catalogue.events.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import kotlin.test.Test
import org.hamcrest.Matchers.containsInAnyOrder
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.events.domain.InvalidEventStateTransitionException
import org.springframework.http.HttpHeaders
import org.springframework.http.MediaType
import org.springframework.test.web.servlet.post
import org.springframework.test.web.servlet.put

/** `POST /events` and `PUT /events/{eventId}` through Spring MVC. */
class EventControllerWebTest : WebSliceTest() {

    private val validBody = """{"title": "Film", "description": "Description", "publicationState": "PUBLISHED"}"""

    @Test
    fun `creating an event answers 201 with its location, etag and representation`() {
        whenever(eventCommands.createEvent(ORGANISER, IDEMPOTENCY_KEY, EVENT.details))
            .thenReturn(IdempotentResult(EVENT, replayed = false))

        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            jsonBody(validBody)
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
            jsonPath("$.publicationState") { value("PUBLISHED") }
            jsonPath("$.version") { value(1) }
        }
    }

    @Test
    fun `an administrator token reaches the use case as an administrator caller`() {
        whenever(eventCommands.createEvent(Caller("admin-1", true), IDEMPOTENCY_KEY, EVENT.details))
            .thenReturn(IdempotentResult(EVENT, replayed = false))

        mvc.post("/events") {
            bearer(ADMIN_TOKEN)
            idempotencyKey()
            jsonBody(validBody)
        }.andExpect {
            status { isCreated() }
        }
    }

    @Test
    fun `invalid fields are all reported at once in the errors list`() {
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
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
    fun `an unsupported API version is rejected before reaching the use case`() {
        mvc.post("/events") {
            asOrganiser()
            idempotencyKey()
            header("X-API-Version", "2.0")
            jsonBody(validBody)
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
