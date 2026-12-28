package it.polito.wa2.catalogue.sessions.adapters.web

import it.polito.wa2.catalogue.sessions.domain.restoredWith
import com.jayway.jsonpath.JsonPath
import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import it.polito.wa2.catalogue.sessions.application.VisibleSession
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotEditableException
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.sessions.domain.SessionPageKey
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import java.util.Base64
import kotlin.test.Test
import kotlin.test.assertFalse
import org.hamcrest.Matchers.containsString
import org.hamcrest.Matchers.nullValue
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import org.springframework.http.HttpHeaders
import org.springframework.test.web.servlet.get
import org.springframework.test.web.servlet.post
import org.springframework.test.web.servlet.put

/**
 * `GET /sessions/{id}`, `GET /events/{eventId}/sessions`, `POST /events/{eventId}/sessions`,
 * `PUT /sessions/{id}` and `POST /sessions/{id}/publication` through Spring MVC.
 */
class SessionControllerWebTest : WebSliceTest() {

    // ---------------------------------------------------------------- reading

    @Test
    fun `an anonymous caller reads a public session with a cacheable representation`() {
        // Arrange
        whenever(sessionQueries.getVisibleSession(SESSION.sessionId, null)).thenReturn(VisibleSession(SESSION, isPublic = true))

        // Act
        mvc.get("/sessions/{sessionId}", "ses-1")

            // Assert
            .andExpect {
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
        // Arrange
        whenever(sessionQueries.getVisibleSession(SESSION.sessionId, ORGANISER)).thenReturn(VisibleSession(SESSION, isPublic = false))

        // Act
        mvc.get("/sessions/{sessionId}", "ses-1") { asOrganiser() }

            // Assert
            .andExpect {
            status { isOk() }
            header { string(HttpHeaders.CACHE_CONTROL, "no-store") }
        }
    }

    @Test
    fun `a conditional read with the current etag answers 304 without a body`() {
        // Arrange
        whenever(sessionQueries.getVisibleSession(SESSION.sessionId, null)).thenReturn(VisibleSession(SESSION, isPublic = true))

        // Act
        mvc.get("/sessions/{sessionId}", "ses-1") {
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }

            // Assert
            .andExpect {
            status { isNotModified() }
            header { string(HttpHeaders.ETAG, "\"1\"") }
            content { string("") }
        }
    }

    @Test
    fun `an unknown session answers the session-not-found problem`() {
        // Arrange
        whenever(sessionQueries.getVisibleSession(SessionId("missing"), null))
            .thenThrow(SessionNotFoundException(SessionId("missing")))

        // Act
        mvc.get("/sessions/{sessionId}", "missing")

            // Assert
            .andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("session_not_found") }
            jsonPath("$.instance") { value("/sessions/missing") }
        }
    }

    // ---------------------------------------------------------------- creation

    @Test
    fun `creating a session parses the body and the event of the path and answers 201`() {
        // Arrange
        whenever(sessionCommands.createSession(ORGANISER, EVENT.eventId, IDEMPOTENCY_KEY, CONFIGURATION))
            .thenReturn(IdempotentResult(SESSION, replayed = false))

        // Act
        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST)
        }

            // Assert
            .andExpect {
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
        // Arrange
        whenever(sessionCommands.createSession(ORGANISER, EVENT.eventId, IDEMPOTENCY_KEY, CONFIGURATION.copy(endsAt = null)))
            .thenReturn(IdempotentResult(SESSION, replayed = false))

        // Act
        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST.replace("\"endsAt\": \"2027-07-10T23:00:00+02:00\",", ""))
        }

            // Assert
            .andExpect {
            status { isCreated() }
        }
    }

    @Test
    fun `a timestamp without offset is a validation failure naming the field`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST.replace("2027-07-10T21:00:00+02:00", "2027-07-10 21:00"))
        }

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.detail") { value(containsString("startsAt")) }
        }
        verifyNoInteractions(sessionCommands)
    }

    @Test
    fun `an invalid price nested in a tier is reported with its path`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/events/{eventId}/sessions", "evt-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody(SESSION_REQUEST.replace("\"12.00\"", "\"12.5\""))
        }

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[0].field") { value("priceTiers[0].price.amount") }
            jsonPath("$.errors[0].code") { value("invalid_format") }
        }
        verifyNoInteractions(sessionCommands)
    }

    // ---------------------------------------------------------------- publication

    @Test
    fun `publishing a session passes the version of If-Match and answers 202`() {
        // Arrange
        val provisioning = SESSION.startProvisioning().restoredWith(version = 2)
        whenever(sessionPublications.publishSession(ORGANISER, SESSION.sessionId, IDEMPOTENCY_KEY, 1L, "req-publish-1"))
            .thenReturn(IdempotentResult(provisioning, replayed = false))

        // Act
        mvc.post("/sessions/{sessionId}/publication", "ses-1") {
            asOrganiser()
            idempotencyKey()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            // The correlation id of the request is handed to the publication, which stores it with the outbox task
            header("X-Request-Id", "req-publish-1")
        }

            // Assert
            .andExpect {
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
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/sessions/{sessionId}/publication", "ses-1") {
            asOrganiser()
            idempotencyKey()
        }

            // Assert
            .andExpect {
            status { isPreconditionRequired() }
            jsonPath("$.code") { value("precondition_required") }
        }
        verifyNoInteractions(sessionPublications)
    }

    @Test
    fun `publishing with a malformed If-Match answers 412`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.post("/sessions/{sessionId}/publication", "ses-1") {
            asOrganiser()
            idempotencyKey()
            header(HttpHeaders.IF_MATCH, "not-an-etag")
        }

            // Assert
            .andExpect {
            status { isPreconditionFailed() }
            jsonPath("$.code") { value("precondition_failed") }
        }
        verifyNoInteractions(sessionPublications)
    }

    // ---------------------------------------------------------------- listing

    private val nextKey = SessionPageKey(SESSION.startsAt, SESSION.sessionId)

    @Test
    fun `the first page of sessions uses the default limit and ends with a null cursor`() {
        // Arrange
        whenever(sessionQueries.listPublicSessions(EVENT.eventId, null, 50)).thenReturn(Page(listOf(SESSION), null))

        // Act
        mvc.get("/events/{eventId}/sessions", "evt-1")

            // Assert
            .andExpect {
            status { isOk() }
            header { string(HttpHeaders.CACHE_CONTROL, "max-age=60, public") }
            jsonPath("$.items[0].sessionId") { value("ses-1") }
            jsonPath("$.limit") { value(50) }
            // Present and null on the last page, as SessionPage requires
            jsonPath("$.nextCursor") { value(nullValue()) }
        }
    }

    @Test
    fun `a limit above the maximum is reduced to 100`() {
        // Arrange
        whenever(sessionQueries.listPublicSessions(EVENT.eventId, null, 100)).thenReturn(Page(emptyList(), null))

        // Act
        mvc.get("/events/{eventId}/sessions?limit=5000000000", "evt-1")

            // Assert
            .andExpect {
            status { isOk() }
            jsonPath("$.limit") { value(100) }
            jsonPath("$.items") { isEmpty() }
        }
    }

    @Test
    fun `the cursor of a page leads to the key of the next one`() {
        // Arrange
        whenever(sessionQueries.listPublicSessions(EVENT.eventId, null, 1)).thenReturn(Page(listOf(SESSION), nextKey))
        whenever(sessionQueries.listPublicSessions(EVENT.eventId, nextKey, 1)).thenReturn(Page(emptyList(), null))

        // Act
        val cursor =
            JsonPath.read<String>(
                mvc.get("/events/{eventId}/sessions?limit=1", "evt-1")
                    .andExpect { status { isOk() } }
                    .andReturn().response.contentAsString,
                "$.nextCursor",
            )

        // Opaque: neither the instant nor the id is readable in the cursor

        // Assert
        assertFalse("ses-1" in cursor || "2027" in cursor, "cursor leaks its key: $cursor")
        mvc.get("/events/{eventId}/sessions?limit=1&cursor={cursor}", "evt-1", cursor).andExpect {
            status { isOk() }
            jsonPath("$.nextCursor") { value(nullValue()) }
        }
    }

    @Test
    fun `a limit below 1 is a validation failure naming the parameter`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/events/{eventId}/sessions?limit=0", "evt-1")

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.errors[0].field") { value("limit") }
            jsonPath("$.errors[0].code") { value("invalid_value") }
        }
        verifyNoInteractions(sessionQueries)
    }

    @Test
    fun `a limit that is not an integer is a malformed parameter`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.get("/events/{eventId}/sessions?limit=ten", "evt-1")

            // Assert
            .andExpect {
            status { isBadRequest() }
            jsonPath("$.code") { value("invalid_parameter") }
        }
        verifyNoInteractions(sessionQueries)
    }

    @Test
    fun `a cursor this service did not issue is a validation failure`() {
        // Arrange
        val forged = Base64.getUrlEncoder().withoutPadding().encodeToString("v1|yesterday|ses-1".toByteArray())

        // Act
        listOf("not a cursor!", forged, "").forEach { cursor ->
            mvc.get("/events/{eventId}/sessions?cursor={cursor}", "evt-1", cursor).andExpect {
                status { isUnprocessableEntity() }
                jsonPath("$.errors[0].field") { value("cursor") }
            }
        }

        // Assert
        verifyNoInteractions(sessionQueries)
    }

    @Test
    fun `the sessions of an event that is not public are not found`() {
        // Arrange
        whenever(sessionQueries.listPublicSessions(EVENT.eventId, null, 50)).thenThrow(EventNotFoundException(EVENT.eventId))

        // Act
        mvc.get("/events/{eventId}/sessions", "evt-1")

            // Assert
            .andExpect {
            status { isNotFound() }
            jsonPath("$.code") { value("event_not_found") }
        }
    }

    // ---------------------------------------------------------------- replacement

    @Test
    fun `replacing a draft session passes the version of If-Match and answers 200`() {
        // Arrange
        whenever(sessionCommands.replaceSession(ORGANISER, SESSION.sessionId, 1L, CONFIGURATION))
            .thenReturn(SESSION.restoredWith(version = 2))

        // Act
        mvc.put("/sessions/{sessionId}", "ses-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(SESSION_REQUEST)
        }

            // Assert
            .andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"2\"")
                string(HttpHeaders.CACHE_CONTROL, "no-store")
            }
            jsonPath("$.state") { value("DRAFT") }
            jsonPath("$.version") { value(2) }
        }
    }

    @Test
    fun `replacing a session that left the draft state answers 409`() {
        // Arrange
        whenever(sessionCommands.replaceSession(ORGANISER, SESSION.sessionId, 1L, CONFIGURATION))
            .thenThrow(SessionNotEditableException(SESSION.sessionId, SessionStatus.READY))

        // Act
        mvc.put("/sessions/{sessionId}", "ses-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(SESSION_REQUEST)
        }

            // Assert
            .andExpect {
            status { isConflict() }
            jsonPath("$.code") { value("conflict") }
        }
    }

    @Test
    fun `replacing a session from a stale version answers 412`() {
        // Arrange
        whenever(sessionCommands.replaceSession(ORGANISER, SESSION.sessionId, 1L, CONFIGURATION))
            .thenThrow(ConcurrentModificationException("stale"))

        // Act
        mvc.put("/sessions/{sessionId}", "ses-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(SESSION_REQUEST)
        }

            // Assert
            .andExpect {
            status { isPreconditionFailed() }
        }
    }

    @Test
    fun `replacing a session without If-Match answers 428`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/sessions/{sessionId}", "ses-1") {
            asOrganiser()
            jsonBody(SESSION_REQUEST)
        }

            // Assert
            .andExpect {
            status { isPreconditionRequired() }
        }
        verifyNoInteractions(sessionCommands)
    }

    @Test
    fun `an invalid replacement is reported field by field`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        mvc.put("/sessions/{sessionId}", "ses-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(SESSION_REQUEST.replace("\"12.00\"", "\"12.5\""))
        }

            // Assert
            .andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[0].field") { value("priceTiers[0].price.amount") }
        }
        verifyNoInteractions(sessionCommands)
    }
}
