package it.polito.wa2.catalogue.events.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import kotlin.test.Test
import org.hamcrest.Matchers.containsInAnyOrder
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import org.springframework.http.HttpHeaders
import org.springframework.test.web.servlet.post

/** `POST /events` through Spring MVC. */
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
}
