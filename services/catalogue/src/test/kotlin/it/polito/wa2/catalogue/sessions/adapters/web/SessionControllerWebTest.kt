package it.polito.wa2.catalogue.sessions.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import kotlin.test.Test
import org.hamcrest.Matchers.containsString
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import org.springframework.http.HttpHeaders
import org.springframework.test.web.servlet.get
import org.springframework.test.web.servlet.post

/** `GET /sessions/{id}`, `POST /events/{eventId}/sessions` and `POST /sessions/{id}/publication` through Spring MVC. */
class SessionControllerWebTest : WebSliceTest() {

    // ---------------------------------------------------------------- reading

    @Test
    fun `an anonymous caller reads a public session with a cacheable representation`() {
        whenever(sessionQueries.getVisibleSession(SESSION.sessionId, null)).thenReturn(SESSION)
        whenever(sessionQueries.isPublic(SESSION)).thenReturn(true)

        mvc.get("/sessions/{sessionId}", "ses-1").andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"1\"")
                string(HttpHeaders.CACHE_CONTROL, "max-age=60, public")
            }
            jsonPath("$.sessionId") { value("ses-1") }
            jsonPath("$.state") { value("DRAFT") }
            jsonPath("$.startsAt") { value("2027-07-10T19:00:00Z") }
            jsonPath("$.startsLocal") { value("2027-07-10T21:00:00") }
            jsonPath("$.priceTiers[0].price.amount") { value("12.00") }
            jsonPath("$.seatPrices[0].seatId") { value("seat-1") }
        }
    }

    @Test
    fun `a session that is not public is never cached`() {
        whenever(sessionQueries.getVisibleSession(SESSION.sessionId, ORGANISER)).thenReturn(SESSION)
        whenever(sessionQueries.isPublic(SESSION)).thenReturn(false)

        mvc.get("/sessions/{sessionId}", "ses-1") { asOrganiser() }.andExpect {
            status { isOk() }
            header { string(HttpHeaders.CACHE_CONTROL, "no-store") }
        }
    }

    @Test
    fun `a conditional read with the current etag answers 304 without a body`() {
        whenever(sessionQueries.getVisibleSession(SESSION.sessionId, null)).thenReturn(SESSION)
        whenever(sessionQueries.isPublic(SESSION)).thenReturn(true)

        mvc.get("/sessions/{sessionId}", "ses-1") {
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }.andExpect {
            status { isNotModified() }
            header { string(HttpHeaders.ETAG, "\"1\"") }
            content { string("") }
        }
    }

    @Test
    fun `an unknown session answers the session-not-found problem`() {
        whenever(sessionQueries.getVisibleSession(SessionId("missing"), null))
            .thenThrow(SessionNotFoundException(SessionId("missing")))

        mvc.get("/sessions/{sessionId}", "missing").andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("session_not_found") }
            jsonPath("$.instance") { value("/sessions/missing") }
        }
    }

    // ---------------------------------------------------------------- creation

    @Test
    fun `creating a session parses the body and the event of the path and answers 201`() {
        whenever(sessionCommands.createSession(ORGANISER, EVENT.eventId, IDEMPOTENCY_KEY, CONFIGURATION))
            .thenReturn(IdempotentResult(SESSION, replayed = false))

        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST)
        }.andExpect {
            status { isCreated() }
            header {
                string(HttpHeaders.LOCATION, "/sessions/ses-1")
                string(HttpHeaders.ETAG, "\"1\"")
            }
            jsonPath("$.eventId") { value("evt-1") }
        }
    }

    @Test
    fun `a session without an end time is accepted with an open end`() {
        whenever(sessionCommands.createSession(ORGANISER, EVENT.eventId, IDEMPOTENCY_KEY, CONFIGURATION.copy(endsAt = null)))
            .thenReturn(IdempotentResult(SESSION, replayed = false))

        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST.replace("\"endsAt\": \"2027-07-10T23:00:00+02:00\",", ""))
        }.andExpect {
            status { isCreated() }
        }
    }

    @Test
    fun `a timestamp without offset is a validation failure naming the field`() {
        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST.replace("2027-07-10T21:00:00+02:00", "2027-07-10 21:00"))
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.detail") { value(containsString("startsAt")) }
        }
        verifyNoInteractions(sessionCommands)
    }

    @Test
    fun `an invalid price nested in a tier is reported with its path`() {
        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST.replace("\"12.00\"", "\"12.5\""))
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[0].field") { value("priceTiers[0].price.amount") }
            jsonPath("$.errors[0].code") { value("invalid_format") }
        }
        verifyNoInteractions(sessionCommands)
    }

    // ---------------------------------------------------------------- publication

    @Test
    fun `publishing a session passes the version of If-Match and answers 202`() {
        val provisioning = SESSION.startProvisioning().copy(version = 2)
        whenever(sessionPublications.publishSession(ORGANISER, SESSION.sessionId, IDEMPOTENCY_KEY, 1L, "req-publish-1"))
            .thenReturn(IdempotentResult(provisioning, replayed = false))

        mvc.post("/sessions/{sessionId}/publication", "ses-1") {
            asOrganiser()
            idempotencyKey()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            // The correlation id of the request is handed to the publication, which stores it with the outbox task
            header("X-Request-Id", "req-publish-1")
        }.andExpect {
            status { isAccepted() }
            header {
                string(HttpHeaders.LOCATION, "/sessions/ses-1")
                string(HttpHeaders.ETAG, "\"2\"")
            }
            jsonPath("$.state") { value("PROVISIONING") }
        }
    }

    @Test
    fun `publishing without If-Match answers 428`() {
        mvc.post("/sessions/{sessionId}/publication", "ses-1") {
            asOrganiser()
            idempotencyKey()
        }.andExpect {
            status { isPreconditionRequired() }
            jsonPath("$.code") { value("precondition_required") }
        }
        verifyNoInteractions(sessionPublications)
    }

    @Test
    fun `publishing with a malformed If-Match answers 412`() {
        mvc.post("/sessions/{sessionId}/publication", "ses-1") {
            asOrganiser()
            idempotencyKey()
            header(HttpHeaders.IF_MATCH, "not-an-etag")
        }.andExpect {
            status { isPreconditionFailed() }
            jsonPath("$.code") { value("precondition_failed") }
        }
        verifyNoInteractions(sessionPublications)
    }
}
