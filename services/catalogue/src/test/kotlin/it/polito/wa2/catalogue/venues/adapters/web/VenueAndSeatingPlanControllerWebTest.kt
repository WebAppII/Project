package it.polito.wa2.catalogue.venues.adapters.web

import com.jayway.jsonpath.JsonPath
import it.polito.wa2.catalogue.common.adapters.web.WebSliceTest
import it.polito.wa2.catalogue.common.domain.Page
import it.polito.wa2.catalogue.idempotency.application.IdempotentResult
import java.util.Base64
import kotlin.test.Test
import kotlin.test.assertFalse
import org.hamcrest.Matchers.containsInAnyOrder
import org.hamcrest.Matchers.equalTo
import org.hamcrest.Matchers.everyItem
import org.hamcrest.Matchers.nullValue
import org.mockito.Mockito.verifyNoInteractions
import org.mockito.kotlin.whenever
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlanNotFoundException
import it.polito.wa2.catalogue.venues.domain.VenueNotFoundException
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import org.springframework.http.HttpHeaders
import org.springframework.test.web.servlet.get
import org.springframework.test.web.servlet.post
import org.springframework.test.web.servlet.put

/**
 * `GET /venues`, `GET /venues/{venueId}`, `POST /venues`, `PUT /venues/{venueId}`,
 * `GET /venues/{venueId}/seating-plans`, `POST /venues/{venueId}/seating-plans` and `GET /seating-plans/{planId}`
 * through Spring MVC.
 */
class VenueAndSeatingPlanControllerWebTest : WebSliceTest() {

    // ---------------------------------------------------------------- reads

    @Test
    fun `the first page of venues is public, keeps the order of the service and uses the default limit`() {
        val other = VENUE.copy(venueId = VenueId("venue-2"), details = VenueDetails("Arena", "Milan", "Europe/Rome"))
        whenever(venueQueries.listVenues(null, 50)).thenReturn(Page(listOf(VENUE, other), null))

        mvc.get("/venues").andExpect {
            status { isOk() }
            jsonPath("$.items.length()") { value(2) }
            jsonPath("$.items[0].venueId") { value("venue-1") }
            jsonPath("$.items[0].organiserId") { value("organiser-1") }
            jsonPath("$.items[0].version") { value(1) }
            jsonPath("$.items[1].venueId") { value("venue-2") }
            jsonPath("$.items[1].name") { value("Arena") }
            jsonPath("$.nextCursor") { value(nullValue()) }
            jsonPath("$.limit") { value(50) }
        }
    }

    @Test
    fun `listing venues when there are none answers a page without items`() {
        whenever(venueQueries.listVenues(null, 50)).thenReturn(Page(emptyList(), null))

        mvc.get("/venues").andExpect {
            status { isOk() }
            content { json("""{"items": [], "nextCursor": null, "limit": 50}""", strict = true) }
        }
    }

    @Test
    fun `a limit of venues above the maximum is reduced to 100`() {
        whenever(venueQueries.listVenues(null, 100)).thenReturn(Page(emptyList(), null))

        mvc.get("/venues?limit=5000000000").andExpect {
            status { isOk() }
            jsonPath("$.limit") { value(100) }
        }
    }

    @Test
    fun `the cursor of a page of venues leads to the key of the next one without revealing it`() {
        whenever(venueQueries.listVenues(null, 1)).thenReturn(Page(listOf(VENUE), VENUE.venueId))
        whenever(venueQueries.listVenues(VENUE.venueId, 1)).thenReturn(Page(emptyList(), null))

        val cursor =
            JsonPath.read<String>(
                mvc.get("/venues?limit=1").andExpect { status { isOk() } }.andReturn().response.contentAsString,
                "$.nextCursor",
            )

        assertFalse("venue-1" in cursor, "cursor leaks its key: $cursor")
        mvc.get("/venues?limit=1&cursor={cursor}", cursor).andExpect {
            status { isOk() }
            jsonPath("$.nextCursor") { value(nullValue()) }
        }
    }

    @Test
    fun `a limit of venues below 1 is a validation failure naming the parameter`() {
        mvc.get("/venues?limit=0").andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.code") { value("validation_failed") }
            jsonPath("$.errors[0].field") { value("limit") }
        }
        verifyNoInteractions(venueQueries)
    }

    @Test
    fun `a venues cursor this service did not issue is a validation failure`() {
        val blankId = Base64.getUrlEncoder().withoutPadding().encodeToString("v1|".toByteArray())

        listOf("not a cursor!", blankId, "").forEach { cursor ->
            mvc.get("/venues?cursor={cursor}", cursor).andExpect {
                status { isUnprocessableEntity() }
                jsonPath("$.errors[0].field") { value("cursor") }
            }
        }
        verifyNoInteractions(venueQueries)
    }

    @Test
    fun `listing venues with an unsupported API version answers 400 before any lookup`() {
        mvc.get("/venues") {
            header("X-API-Version", "2.0")
        }.andExpect {
            status { isBadRequest() }
        }
        verifyNoInteractions(venueQueries)
    }

    @Test
    fun `a venue is public and answers 200 with its etag and representation`() {
        whenever(venueQueries.getVenue(VENUE.venueId)).thenReturn(VENUE)

        mvc.get("/venues/{venueId}", "venue-1").andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"1\"")
                string(HttpHeaders.CACHE_CONTROL, "no-cache, public")
            }
            jsonPath("$.venueId") { value("venue-1") }
            jsonPath("$.address") { value("Turin") }
            jsonPath("$.timeZone") { value("Europe/Rome") }
        }
    }

    @Test
    fun `a venue whose etag matches If-None-Match answers 304 without a body`() {
        whenever(venueQueries.getVenue(VENUE.venueId)).thenReturn(VENUE)

        mvc.get("/venues/{venueId}", "venue-1") {
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }.andExpect {
            status { isNotModified() }
            header { string(HttpHeaders.ETAG, "\"1\"") }
            content { string("") }
        }
    }

    @Test
    fun `a venue whose etag is stale is returned in full`() {
        whenever(venueQueries.getVenue(VENUE.venueId)).thenReturn(VENUE.copy(version = 2))

        mvc.get("/venues/{venueId}", "venue-1") {
            header(HttpHeaders.IF_NONE_MATCH, "\"1\"")
        }.andExpect {
            status { isOk() }
            header { string(HttpHeaders.ETAG, "\"2\"") }
            jsonPath("$.version") { value(2) }
        }
    }

    @Test
    fun `a missing venue answers 404 as a problem document`() {
        whenever(venueQueries.getVenue(VenueId("missing"))).thenThrow(VenueNotFoundException(VenueId("missing")))

        mvc.get("/venues/{venueId}", "missing").andExpect {
            status { isNotFound() }
            content { contentType("application/problem+json") }
            jsonPath("$.code") { value("venue_not_found") }
            jsonPath("$.instance") { value("/venues/missing") }
        }
    }

    @Test
    fun `listing the seating plans of a venue is public and returns them with their seats in service order`() {
        val second = PLAN.copy(planId = PlanId("plan-2"), version = 2, name = "Balcony")
        whenever(seatingPlanQueries.listSeatingPlans(VENUE.venueId, null, 50)).thenReturn(Page(listOf(PLAN, second), null))

        mvc.get("/venues/{venueId}/seating-plans", "venue-1").andExpect {
            status { isOk() }
            jsonPath("$.items.length()") { value(2) }
            jsonPath("$.items[0].planId") { value("plan-1") }
            jsonPath("$.items[0].venueId") { value("venue-1") }
            jsonPath("$.items[0].version") { value(1) }
            jsonPath("$.items[0].seats[0].seatId") { value("seat-1") }
            jsonPath("$.items[0].seats[0].row") { value("A") }
            jsonPath("$.items[1].planId") { value("plan-2") }
            jsonPath("$.items[1].version") { value(2) }
            jsonPath("$.nextCursor") { value(nullValue()) }
            jsonPath("$.limit") { value(50) }
        }
    }

    @Test
    fun `a venue without seating plans answers a page without items`() {
        whenever(seatingPlanQueries.listSeatingPlans(VENUE.venueId, null, 50)).thenReturn(Page(emptyList(), null))

        mvc.get("/venues/{venueId}/seating-plans", "venue-1").andExpect {
            status { isOk() }
            content { json("""{"items": [], "nextCursor": null, "limit": 50}""", strict = true) }
        }
    }

    @Test
    fun `the cursor of a page of seating plans leads to the version after which the next one starts`() {
        whenever(seatingPlanQueries.listSeatingPlans(VENUE.venueId, null, 1)).thenReturn(Page(listOf(PLAN), 1L))
        whenever(seatingPlanQueries.listSeatingPlans(VENUE.venueId, 1L, 1)).thenReturn(Page(emptyList(), null))

        val cursor =
            JsonPath.read<String>(
                mvc.get("/venues/{venueId}/seating-plans?limit=1", "venue-1")
                    .andExpect { status { isOk() } }
                    .andReturn().response.contentAsString,
                "$.nextCursor",
            )

        mvc.get("/venues/{venueId}/seating-plans?limit=1&cursor={cursor}", "venue-1", cursor).andExpect {
            status { isOk() }
            jsonPath("$.nextCursor") { value(nullValue()) }
        }
    }

    @Test
    fun `a seating plans cursor this service did not issue is a validation failure`() {
        fun cursorOf(text: String) = Base64.getUrlEncoder().withoutPadding().encodeToString(text.toByteArray())

        listOf("not a cursor!", cursorOf("v1|"), cursorOf("v1|two"), cursorOf("v1|0"), "").forEach { cursor ->
            mvc.get("/venues/{venueId}/seating-plans?cursor={cursor}", "venue-1", cursor).andExpect {
                status { isUnprocessableEntity() }
                jsonPath("$.errors[0].field") { value("cursor") }
            }
        }
        verifyNoInteractions(seatingPlanQueries)
    }

    @Test
    fun `a limit of seating plans below 1 is a validation failure naming the parameter`() {
        mvc.get("/venues/{venueId}/seating-plans?limit=0", "venue-1").andExpect {
            status { isUnprocessableEntity() }
            jsonPath("$.errors[0].field") { value("limit") }
        }
        verifyNoInteractions(seatingPlanQueries)
    }

    @Test
    fun `the seating plans of a missing venue answer 404 as a problem document`() {
        whenever(seatingPlanQueries.listSeatingPlans(VenueId("missing"), null, 50))
            .thenThrow(VenueNotFoundException(VenueId("missing")))

        mvc.get("/venues/{venueId}/seating-plans", "missing").andExpect {
            status { isNotFound() }
            content { contentType("application/problem+json") }
            jsonPath("$.code") { value("venue_not_found") }
            jsonPath("$.instance") { value("/venues/missing/seating-plans") }
        }
    }

    @Test
    fun `listing seating plans with an unsupported API version answers 400 before any lookup`() {
        mvc.get("/venues/{venueId}/seating-plans", "venue-1") {
            header("X-API-Version", "2.0")
        }.andExpect {
            status { isBadRequest() }
        }
        verifyNoInteractions(seatingPlanQueries)
    }

    @Test
    fun `a seating plan is public and answers 200 with its etag and seats`() {
        whenever(seatingPlanQueries.getSeatingPlan(PLAN.planId)).thenReturn(PLAN)

        mvc.get("/seating-plans/{planId}", "plan-1").andExpect {
            status { isOk() }
            header {
                string(HttpHeaders.ETAG, "\"1\"")
                string(HttpHeaders.CACHE_CONTROL, "no-cache, public")
            }
            jsonPath("$.planId") { value("plan-1") }
            jsonPath("$.venueId") { value("venue-1") }
            jsonPath("$.seats[0].seatId") { value("seat-1") }
            jsonPath("$.seats[0].sector") { value("Main") }
        }
    }

    @Test
    fun `a seating plan whose etag matches If-None-Match answers 304 without a body`() {
        whenever(seatingPlanQueries.getSeatingPlan(PLAN.planId)).thenReturn(PLAN)

        mvc.get("/seating-plans/{planId}", "plan-1") {
            header(HttpHeaders.IF_NONE_MATCH, "W/\"1\"")
        }.andExpect {
            status { isNotModified() }
            header { string(HttpHeaders.ETAG, "\"1\"") }
            content { string("") }
        }
    }

    @Test
    fun `a missing seating plan answers 404 as a problem document`() {
        whenever(seatingPlanQueries.getSeatingPlan(PlanId("missing")))
            .thenThrow(SeatingPlanNotFoundException(PlanId("missing")))

        mvc.get("/seating-plans/{planId}", "missing").andExpect {
            status { isNotFound() }
            content { contentType("application/problem+json") }
            jsonPath("$.code") { value("seating_plan_not_found") }
            jsonPath("$.instance") { value("/seating-plans/missing") }
        }
    }

    // ---------------------------------------------------------------- creation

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
