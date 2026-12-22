package it.polito.wa2.catalogue.venues.adapters.web

import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import kotlin.test.Test
import org.hamcrest.Matchers.containsInAnyOrder
import org.hamcrest.Matchers.equalTo
import org.hamcrest.Matchers.everyItem
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import org.springframework.http.HttpHeaders
import org.springframework.test.web.servlet.post
import org.springframework.test.web.servlet.put

/** `POST /venues`, `PUT /venues/{venueId}` and `POST /venues/{venueId}/seating-plans` through Spring MVC. */
class VenueAndSeatingPlanControllerWebTest : WebSliceTest() {

    @Test
    fun `creating a venue answers 201 with its location, etag and representation`() {
        whenever(venueCommands.createVenue(ORGANISER, IDEMPOTENCY_KEY, VENUE.details))
            .thenReturn(IdempotentResult(VENUE, replayed = false))

        mvc.post("/venues") {
            asOrganiser()
            idempotencyKey()
            jsonBody("""{"name": "Hall", "address": "Turin", "timeZone": "Europe/Rome"}""")
        }.andExpect {
            status { isCreated() }
            header {
                string(HttpHeaders.LOCATION, "/venues/venue-1")
                string(HttpHeaders.ETAG, "\"1\"")
            }
            jsonPath("$.venueId") { value("venue-1") }
            jsonPath("$.timeZone") { value("Europe/Rome") }
        }
    }

    @Test
    fun `a venue with blank fields reports every one of them as required`() {
        mvc.post("/venues") {
            asOrganiser()
            idempotencyKey()
            jsonBody("""{"name": "", "address": " ", "timeZone": ""}""")
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[*].field") { value(containsInAnyOrder("name", "address", "timeZone")) }
            jsonPath("$.errors[*].code") { value(everyItem(equalTo("required"))) }
        }
        verifyNoInteractions(venueCommands)
    }

    @Test
    fun `creating a seating plan passes the venue of the path and answers 201`() {
        whenever(seatingPlanCommands.createSeatingPlan(ORGANISER, VENUE.venueId, IDEMPOTENCY_KEY, "Main", listOf(SEAT)))
            .thenReturn(IdempotentResult(PLAN, replayed = false))

        mvc.post("/venues/{venueId}/seating-plans", "venue-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody("""{"name": "Main", "seats": [{"seatId": "seat-1", "sector": "Main", "row": "A", "number": "1"}]}""")
        }.andExpect {
            status { isCreated() }
            header { string(HttpHeaders.LOCATION, "/seating-plans/plan-1") }
            jsonPath("$.venueId") { value("venue-1") }
            jsonPath("$.seats[0].seatId") { value("seat-1") }
        }
    }

    @Test
    fun `an invalid seat inside a seating plan is reported with its path`() {
        mvc.post("/venues/{venueId}/seating-plans", "venue-1") {
            asOrganiser()
            idempotencyKey()
            jsonBody("""{"name": "Main", "seats": [{"seatId": "", "sector": "Main", "row": "A", "number": "1"}]}""")
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[0].field") { value("seats[0].seatId") }
            jsonPath("$.errors[0].code") { value("required") }
        }
        verifyNoInteractions(seatingPlanCommands)
    }

    // ---------------------------------------------------------------- replacement

    private val renamedBody = """{"name": "New Hall", "address": "Turin", "timeZone": "Europe/Rome"}"""
    private val renamed = VenueDetails("New Hall", "Turin", "Europe/Rome")

    @Test
    fun `replacing a venue passes the version of If-Match and answers 200 with the new etag`() {
        whenever(venueCommands.replaceVenue(ORGANISER, VENUE.venueId, 1L, renamed))
            .thenReturn(VENUE.copy(details = renamed, version = 2))

        mvc.put("/venues/{venueId}", "venue-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(renamedBody)
        }.andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"2\"")
                string(HttpHeaders.CACHE_CONTROL, "no-store")
            }
            jsonPath("$.name") { value("New Hall") }
            jsonPath("$.version") { value(2) }
        }
    }

    @Test
    fun `replacing a venue without If-Match answers 428`() {
        mvc.put("/venues/{venueId}", "venue-1") {
            asOrganiser()
            jsonBody(renamedBody)
        }.andExpect {
            status { isPreconditionRequired() }
            jsonPath("$.code") { value("precondition_required") }
        }
        verifyNoInteractions(venueCommands)
    }

    @Test
    fun `replacing a venue from a stale version answers 412`() {
        whenever(venueCommands.replaceVenue(ORGANISER, VENUE.venueId, 1L, renamed))
            .thenThrow(ConcurrentModificationException("stale"))

        mvc.put("/venues/{venueId}", "venue-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(renamedBody)
        }.andExpect {
            status { isPreconditionFailed() }
            jsonPath("$.code") { value("precondition_failed") }
        }
    }

    @Test
    fun `replacing a venue with invalid fields reports them all before any lookup`() {
        mvc.put("/venues/{venueId}", "venue-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody("""{"name": "", "address": "", "timeZone": ""}""")
        }.andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[*].field") { value(containsInAnyOrder("name", "address", "timeZone")) }
        }
        verifyNoInteractions(venueCommands)
    }

    @Test
    fun `an unknown field in the replacement is refused`() {
        mvc.put("/venues/{venueId}", "venue-1") {
            asOrganiser()
            header(HttpHeaders.IF_MATCH, "\"1\"")
            jsonBody(renamedBody.replace("}", ""","organiserId": "someone-else"}"""))
        }.andExpect {
            status { isBadRequest() }
        }
        verifyNoInteractions(venueCommands)
    }
}
