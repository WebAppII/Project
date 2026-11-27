package it.polito.wa2.catalogue.adapters.inbound.web.common

import it.polito.wa2.catalogue.domain.common.Page
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull

class PaginationTest {

    @Test
    fun `limit defaults to 50 and is clamped to 100`() {
        assertEquals(50, Pagination.limit(null))
        assertEquals(1, Pagination.limit("1"))
        assertEquals(100, Pagination.limit("100"))
        assertEquals(100, Pagination.limit("500"))
        assertEquals(100, Pagination.limit("99999999999999999999"))
    }

    @Test
    fun `limit below 1 is a 422 and a non-integer limit is a 400`() {
        assertFailsWith<InvalidRequestFieldException> { Pagination.limit("0") }
        assertFailsWith<InvalidRequestFieldException> { Pagination.limit("-3") }
        assertFailsWith<InvalidRequestParameterException> { Pagination.limit("ten") }
        assertFailsWith<InvalidRequestParameterException> { Pagination.limit("1.5") }
    }

    @Test
    fun `a cursor round-trips its sort key and is opaque`() {
        val cursor = Pagination.encodeCursor("ses1", "2027-07-15T19:00:00Z", "ses_a|b")
        val decoded = Pagination.decodeCursor(cursor, "ses1", arity = 2) { it }
        assertEquals(listOf("2027-07-15T19:00:00Z", "ses_a|b"), decoded)
        assert(!cursor.contains("ses_a")) { "the cursor must not expose its key in clear" }
    }

    @Test
    fun `no cursor means the first page`() {
        assertNull(Pagination.decodeCursor(null, "evt1", arity = 1) { it })
    }

    @Test
    fun `a malformed or foreign cursor is a 422`() {
        val sessionCursor = Pagination.encodeCursor("ses1", "2027-07-15T19:00:00Z", "ses_a")
        assertFailsWith<InvalidRequestFieldException> { Pagination.decodeCursor("%%%", "evt1", 1) { it } }
        assertFailsWith<InvalidRequestFieldException> { Pagination.decodeCursor(sessionCursor, "evt1", 1) { it } }
        val badKey = Pagination.encodeCursor("ses1", "not-an-instant", "ses_a")
        assertFailsWith<InvalidRequestFieldException> {
            Pagination.decodeCursor(badKey, "ses1", 2) { (startsAt) -> java.time.Instant.parse(startsAt) }
        }
    }

    @Test
    fun `the lookahead row only signals a next page`() {
        val more = Page.fromLookahead(listOf(1, 2, 3), limit = 2) { it }
        assertEquals(listOf(1, 2), more.items)
        assertEquals(2, more.nextKey)

        val last = Page.fromLookahead(listOf(1, 2), limit = 2) { it }
        assertEquals(listOf(1, 2), last.items)
        assertNull(last.nextKey)

        assertNull(Page.fromLookahead(emptyList<Int>(), limit = 2) { it }.nextKey)
    }
}
