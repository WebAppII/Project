package it.polito.wa2.catalogue.integration

import com.jayway.jsonpath.JsonPath
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.contract.Contracts
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.http.HttpHeaders
import org.springframework.mock.web.MockHttpServletResponse
import org.springframework.test.web.servlet.MockMvc
import org.springframework.test.web.servlet.get

/**
 * The public catalogue reads from HTTP down to the migrated PostgreSQL schema (L21 Part 03, L22): routing,
 * security filters, controllers, services, the JPA adapters and the SQL ordering run for real on committed
 * data. Every response is also checked against `docs/openapi/catalogue-api.yaml`.
 *
 * Owner, administrator and other callers send bearer tokens from [IntegrationTestTokens], so the wrong-owner
 * family (L24 slide 972) runs through the real security chain and the real visibility rules. The statement
 * counts guard the reads against N+1 queries (L18 slides 334-336).
 *
 * The database is shared with the other integration tests, so each test creates its own rows with a unique
 * prefix and only asserts on those. Identifiers of one test differ only in their last character, so their
 * order is the same under any collation.
 */
class CatalogueReadsHttpIntegrationTest : PostgresIntegrationTest() {

    @Autowired
    private lateinit var mvc: MockMvc

    // ---------------------------------------------------------------- venues

    @Test
    fun `GET venues pages through the stored venues in venue id order`() {
        // Arrange
        val prefix = uniqueId("ven")
        // Inserted in reverse order: the response order must come from the query, not from the insertion
        val third = aVenueWithId("$prefix-3")
        val second = aVenueWithId("$prefix-2")
        val first = aVenueWithId("$prefix-1")

        // A small page size makes the walk cross page boundaries through real cursors
        val ids = mutableListOf<String>()
        var cursor: String? = null

        // Act
        do {
            val response = get("/venues?limit=2" + (cursor?.let { "&cursor=$it" } ?: ""))
            assertEquals(200, response.status)
            val page = JsonPath.read<List<String>>(response.contentAsString, "$.items[*].venueId")
            assertTrue(page.size <= 2, "a page holds more items than its limit")
            ids += page
            cursor = JsonPath.read<String?>(response.contentAsString, "$.nextCursor")
        } while (cursor != null)

        // Assert
        assertEquals(
            listOf(first, second, third).map { it.venueId.value },
            ids.filter { it.startsWith(prefix) },
        )
        assertEquals(ids.size, ids.toSet().size, "a venue is listed twice")
    }

    @Test
    fun `GET a venue answers its etag and revalidates it until the venue changes`() {
        // Arrange
        val venue = aVenue()
        val path = "/venues/${venue.venueId.value}"

        // Act
        val first = get(path)

        // Assert
        assertEquals(200, first.status)
        assertEquals("\"1\"", first.getHeader(HttpHeaders.ETAG))
        assertEquals("no-cache, public", first.getHeader(HttpHeaders.CACHE_CONTROL))
        assertEquals("Hall", JsonPath.read(first.contentAsString, "$.name"))

        val unchanged = get(path, ifNoneMatch = "\"1\"")
        assertEquals(304, unchanged.status)
        assertEquals("", unchanged.contentAsString)

        inTx { venuePort.save(venue.replaceDetails(VenueDetails("New Hall", "Turin", "Europe/Rome"))) }

        val changed = get(path, ifNoneMatch = "\"1\"")
        assertEquals(200, changed.status)
        assertEquals("\"2\"", changed.getHeader(HttpHeaders.ETAG))
        assertEquals("New Hall", JsonPath.read(changed.contentAsString, "$.name"))
    }

    @Test
    fun `GET a missing venue answers 404`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val response = get("/venues/${uniqueId("ven")}")

        // Assert
        assertEquals(404, response.status)
        assertEquals("venue_not_found", JsonPath.read(response.contentAsString, "$.code"))
    }

    // ---------------------------------------------------------------- seating plans

    @Test
    fun `GET the seating plans of a venue lists them by version with their seats in seat id order`() {
        // Arrange
        val venue = aVenue()
        val v1 = aPlan(venue, seats("b1", "a1"))
        val v2 = aPlan(venue, seats("c1"))

        // Act
        val response = get("/venues/${venue.venueId.value}/seating-plans")

        // Assert
        assertEquals(200, response.status)
        val body = response.contentAsString
        assertEquals(listOf(v1.planId.value, v2.planId.value), JsonPath.read<List<String>>(body, "$.items[*].planId"))
        assertEquals(listOf(1, 2), JsonPath.read<List<Int>>(body, "$.items[*].version"))
        assertEquals(listOf("a1", "b1"), JsonPath.read<List<String>>(body, "$.items[0].seats[*].seatId"))
        assertEquals(listOf("c1"), JsonPath.read<List<String>>(body, "$.items[1].seats[*].seatId"))
        assertEquals(null, JsonPath.read<String?>(body, "$.nextCursor"))
    }

    @Test
    fun `GET the seating plans of a venue pages through them by version, each with its own seats`() {
        // Arrange
        val venue = aVenue()
        val plans = listOf(aPlan(venue, seats("a1")), aPlan(venue, seats("b1")), aPlan(venue, seats("c1", "c2")))
        val path = "/venues/${venue.venueId.value}/seating-plans?limit=2"

        // Act
        val first = get(path)

        // Assert
        assertEquals(200, first.status)
        assertEquals(plans.take(2).map { it.planId.value }, JsonPath.read<List<String>>(first.contentAsString, "$.items[*].planId"))
        val cursor = JsonPath.read<String>(first.contentAsString, "$.nextCursor")

        val second = get("$path&cursor=$cursor")
        assertEquals(200, second.status)
        assertEquals(listOf(plans[2].planId.value), JsonPath.read<List<String>>(second.contentAsString, "$.items[*].planId"))
        assertEquals(listOf("c1", "c2"), JsonPath.read<List<String>>(second.contentAsString, "$.items[0].seats[*].seatId"))
        assertEquals(null, JsonPath.read<String?>(second.contentAsString, "$.nextCursor"))
    }

    @Test
    fun `GET the seating plans of a venue without plans answers a page without items`() {
        // Arrange
        val venue = aVenue()

        // Act
        val response = get("/venues/${venue.venueId.value}/seating-plans")

        // Assert
        assertEquals(200, response.status)
        assertEquals(0, JsonPath.read<List<Any>>(response.contentAsString, "$.items").size)
        assertEquals(null, JsonPath.read<String?>(response.contentAsString, "$.nextCursor"))
    }

    @Test
    fun `GET the seating plans of a missing venue answers 404`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val response = get("/venues/${uniqueId("ven")}/seating-plans")

        // Assert
        assertEquals(404, response.status)
        assertEquals("venue_not_found", JsonPath.read(response.contentAsString, "$.code"))
    }

    @Test
    fun `GET a seating plan answers its seats in seat id order and revalidates its etag`() {
        // Arrange
        val plan = aPlan(aVenue(), seats("b1", "a1"))
        val path = "/seating-plans/${plan.planId.value}"

        // Act
        val response = get(path)

        // Assert
        assertEquals(200, response.status)
        assertEquals("\"1\"", response.getHeader(HttpHeaders.ETAG))
        assertEquals(listOf("a1", "b1"), JsonPath.read<List<String>>(response.contentAsString, "$.seats[*].seatId"))

        assertEquals(304, get(path, ifNoneMatch = "\"1\"").status)
    }

    @Test
    fun `GET a missing seating plan answers 404`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val response = get("/seating-plans/${uniqueId("plan")}")

        // Assert
        assertEquals(404, response.status)
        assertEquals("seating_plan_not_found", JsonPath.read(response.contentAsString, "$.code"))
    }

    // ---------------------------------------------------------------- events

    @Test
    fun `walking the pages of GET events returns every published event once in id order and no other`() {
        // Arrange
        val prefix = uniqueId("evt")
        val published = listOf("$prefix-3", "$prefix-1", "$prefix-2").map { anEventWithId(it, EventPublicationState.PUBLISHED) }
        val draft = anEventWithId("$prefix-4", EventPublicationState.DRAFT)

        // A small page size makes the walk cross page boundaries through real cursors
        val seen = mutableListOf<String>()
        var cursor: String? = null

        // Act
        do {
            val response = get("/events?limit=2" + (cursor?.let { "&cursor=$it" } ?: ""))
            assertEquals(200, response.status)
            assertEquals("max-age=60, public", response.getHeader(HttpHeaders.CACHE_CONTROL))
            seen += JsonPath.read<List<String>>(response.contentAsString, "$.items[*].eventId")
            cursor = JsonPath.read<String?>(response.contentAsString, "$.nextCursor")
        } while (cursor != null)

        // Assert
        assertEquals(published.map { it.eventId.value }.sorted(), seen.filter { it.startsWith(prefix) })
        assertFalse(draft.eventId.value in seen, "a draft event is listed")
        assertEquals(seen.size, seen.toSet().size, "an event is listed twice")
    }

    @Test
    fun `GET a published event is public, cacheable and revalidates its etag`() {
        // Arrange
        val event = anEvent()
        val path = "/events/${event.eventId.value}"

        // Act
        val response = get(path)

        // Assert
        assertEquals(200, response.status)
        assertEquals("\"1\"", response.getHeader(HttpHeaders.ETAG))
        assertEquals("max-age=60, public", response.getHeader(HttpHeaders.CACHE_CONTROL))
        assertEquals("PUBLISHED", JsonPath.read(response.contentAsString, "$.publicationState"))

        assertEquals(304, get(path, ifNoneMatch = "\"1\"").status)
    }

    @Test
    fun `GET a draft or archived event anonymously answers 404 as if it did not exist`() {
        // Arrange (inline inputs or shared fixtures)

        listOf(EventPublicationState.DRAFT, EventPublicationState.ARCHIVED).forEach { state ->
            val hidden = anEventWithId(uniqueId("evt"), state)

            // Act
            val response = get("/events/${hidden.eventId.value}")

            // Assert
            assertEquals(404, response.status, "$state event")
            assertEquals("event_not_found", JsonPath.read(response.contentAsString, "$.code"))
            assertTrue(response.getHeader(HttpHeaders.ETAG) == null, "a hidden event leaks its ETag")
        }
    }

    // ---------------------------------------------------------------- wrong owner (L24)

    private val ownerToken get() = IntegrationTestTokens.token("ORGANIZER", organiser.value)
    private val otherOrganiserToken = IntegrationTestTokens.token("ORGANIZER", uniqueId("org"))
    private val adminToken = IntegrationTestTokens.token("ADMIN", uniqueId("admin"))
    private val customerToken = IntegrationTestTokens.token("CUSTOMER", uniqueId("cus"))

    @Test
    fun `the owner and an administrator read a draft event that no cache may store`() {
        // Arrange
        val draft = anEventWithId(uniqueId("evt"), EventPublicationState.DRAFT)

        listOf(ownerToken, adminToken).forEach { token ->

            // Act
            val response = get("/events/${draft.eventId.value}", bearer = token)

            // Assert
            assertEquals(200, response.status)
            assertEquals("no-store", response.getHeader(HttpHeaders.CACHE_CONTROL))
            assertEquals("DRAFT", JsonPath.read(response.contentAsString, "$.publicationState"))
        }
    }

    @Test
    fun `to another organiser and to a customer a draft or archived event does not exist`() {
        // Arrange (inline inputs or shared fixtures)

        listOf(EventPublicationState.DRAFT, EventPublicationState.ARCHIVED).forEach { state ->
            val hidden = anEventWithId(uniqueId("evt"), state)

            listOf(otherOrganiserToken, customerToken).forEach { token ->

                // Act
                val response = get("/events/${hidden.eventId.value}", bearer = token)

                // Assert
                assertEquals(404, response.status, "$state event")
                assertEquals("event_not_found", JsonPath.read(response.contentAsString, "$.code"))
            }
        }
    }

    @Test
    fun `the owner of a draft event does not find it in the public listing`() {
        // Arrange
        val draft = anEventWithId(uniqueId("evt"), EventPublicationState.DRAFT)

        val seen = mutableListOf<String>()
        var cursor: String? = null

        // Act
        do {
            val response = get("/events?limit=100" + (cursor?.let { "&cursor=$it" } ?: ""), bearer = ownerToken)
            seen += JsonPath.read<List<String>>(response.contentAsString, "$.items[*].eventId")
            cursor = JsonPath.read<String?>(response.contentAsString, "$.nextCursor")
        } while (cursor != null)

        // Assert
        assertFalse(draft.eventId.value in seen, "the public catalogue lists a draft for its owner")
    }

    @Test
    fun `a published event reads the same for every caller`() {
        // Arrange
        val event = anEvent()
        val path = "/events/${event.eventId.value}"

        // Act
        val bodies = listOf(null, ownerToken, otherOrganiserToken, customerToken).map { token ->
            get(path, bearer = token).also { assertEquals(200, it.status) }.contentAsString
        }

        // Assert
        assertEquals(1, bodies.toSet().size, "a public representation differs by caller")
    }

    @Test
    fun `an invalid bearer token on a public read is refused with 401`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val response = get("/events/${anEvent().eventId.value}", bearer = "not-a-test-token")

        // Assert
        assertEquals(401, response.status)
        assertEquals("unauthorized", JsonPath.read(response.contentAsString, "$.code"))
    }

    // ---------------------------------------------------------------- statement counts (L18)

    @Test
    fun `a page of events costs one statement whatever its size`() {
        // Arrange
        repeat(5) { anEvent() }

        val small = statementsPreparedBy { assertEquals(200, get("/events?limit=2").status) }

        // Act
        val large = statementsPreparedBy { assertEquals(200, get("/events?limit=5").status) }

        // Assert
        assertEquals(1, small)
        assertEquals(small, large)
    }

    @Test
    fun `the list of venues costs one statement whatever the number of venues`() {
        // Arrange
        aVenue()
        val before = statementsPreparedBy { assertEquals(200, get("/venues?limit=2").status) }
        repeat(3) { aVenue() }

        // Act
        val after = statementsPreparedBy { assertEquals(200, get("/venues?limit=5").status) }

        // Assert
        assertEquals(1, before)
        assertEquals(before, after)
    }

    @Test
    fun `the seating plans of a venue cost three statements whatever the number of plans`() {
        // Arrange
        val small = aVenue().also { aPlan(it) }
        val large = aVenue().also { venue -> repeat(3) { aPlan(venue, seats("a1", "a2", "a3")) } }

        val smallCount = statementsPreparedBy { assertEquals(200, get("/venues/${small.venueId.value}/seating-plans").status) }

        // Act
        val largeCount = statementsPreparedBy { assertEquals(200, get("/venues/${large.venueId.value}/seating-plans").status) }

        // The venue lookup, the plans, and the seats of every plan in one query

        // Assert
        assertEquals(3, smallCount)
        assertEquals(smallCount, largeCount)
    }

    @Test
    fun `a single venue, seating plan or event costs at most two statements`() {
        // Arrange
        val venue = aVenue()
        val plan = aPlan(venue)

        // Act
        val event = anEvent()

        // Assert
        assertEquals(1, statementsPreparedBy { assertEquals(200, get("/venues/${venue.venueId.value}").status) })
        // The plan, then its seats
        assertEquals(2, statementsPreparedBy { assertEquals(200, get("/seating-plans/${plan.planId.value}").status) })
        assertEquals(1, statementsPreparedBy { assertEquals(200, get("/events/${event.eventId.value}").status) })
    }

    // ---------------------------------------------------------------- helpers

    /**
     * Sends a GET, anonymous unless [bearer] is given, and checks the response against the OpenAPI document
     * before returning it.
     */
    private fun get(uri: String, ifNoneMatch: String? = null, bearer: String? = null): MockHttpServletResponse {
        val result =
            mvc.get(uri) {
                ifNoneMatch?.let { header(HttpHeaders.IF_NONE_MATCH, it) }
                bearer?.let { header(HttpHeaders.AUTHORIZATION, "Bearer $it") }
            }.andReturn()
        val response = result.response
        Contracts.catalogue.verifyResponse(
            "GET",
            result.request.requestURI.orEmpty(),
            response.status,
            response.contentType,
            { response.getHeader(it) },
            response.contentAsString,
        )
        return response
    }

    private fun aVenueWithId(id: String): Venue =
        inTx { venuePort.create(Venue.create(VenueId(id), organiser, VenueDetails("Hall", "Turin", "Europe/Rome"))) }

    /** Stores an event directly in [state]: the domain only creates events as DRAFT. */
    private fun anEventWithId(id: String, state: EventPublicationState): Event =
        inTx { eventPort.create(Event(EventId(id), organiser, EventDetails("Film", "Description", state), version = 1)) }
}
