package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.sessions.domain.restoredWith
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionPageKey
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import java.time.OffsetDateTime
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * Queries and writes of the session aggregate on the migrated schema: keyset pagination (L18),
 * the replacement of the pricing rows under their foreign keys, and the number of statements
 * each load costs, so that an N+1 regression fails a test (L22 slide 55).
 */
class SessionQueriesIntegrationTest : PostgresIntegrationTest() {

    @Test
    fun `walking the session pages of an event returns every session once in start order`() {
        // Arrange
        val venue = aVenue()
        val plan = aPlan(venue)
        val event = anEvent()
        val prefix = uniqueId("ses")
        // Three sessions share a start instant: the session id must break the tie
        listOf(
            "$prefix-e" to "2027-07-12T21:00:00+02:00",
            "$prefix-c" to "2027-07-11T21:00:00+02:00",
            "$prefix-a" to "2027-07-11T21:00:00+02:00",
            "$prefix-d" to "2027-07-10T21:00:00+02:00",
            "$prefix-b" to "2027-07-11T21:00:00+02:00"
        ).forEach { (id, startsAt) ->
            aSession(event, venue, plan, SessionId(id), OffsetDateTime.parse(startsAt))
        }

        // Act
        val pages = generateSequence(readPage(event.eventId, after = null)) { previous ->
            if (previous.size < PAGE_SIZE) null else readPage(event.eventId, previous.last().pageKey())
        }.toList()

        // Assert
        assertEquals(
            listOf("$prefix-d", "$prefix-a", "$prefix-b", "$prefix-c", "$prefix-e"),
            pages.flatten().map { it.sessionId.value }
        )
    }

    @Test
    fun `replacing the pricing of a session rewrites its tier and seat price rows`() {
        // Arrange
        val venue = aVenue()
        val plan = aPlan(venue)
        val session = aSession(anEvent(), venue, plan)

        // Act
        inTx {
            sessionPort.save(
                session.restoredWith(
                    priceTiers = listOf(
                        PriceTier(PriceTierId("premium"), "Premium", Money.parseEur("18.00")),
                        PriceTier(PriceTierId("vip"), "VIP", Money.parseEur("30.00"))
                    ),
                    seatPrices = listOf(SeatPrice(SeatId("a1"), PriceTierId("vip")), SeatPrice(SeatId("a2"), PriceTierId("premium")))
                )
            )
        }

        // Assert
        assertEquals(
            listOf(
                mapOf("price_tier_id" to "premium", "amount" to "18.00"),
                mapOf("price_tier_id" to "vip", "amount" to "30.00")
            ),
            jdbc.queryForList(
                "select price_tier_id, amount from session_price_tiers where session_id = ? order by price_tier_id",
                session.sessionId.value
            )
        )
        assertEquals(
            listOf(
                mapOf("seat_id" to "a1", "price_tier_id" to "vip"),
                mapOf("seat_id" to "a2", "price_tier_id" to "premium")
            ),
            jdbc.queryForList(
                "select seat_id, price_tier_id from session_seat_prices where session_id = ? order by seat_id",
                session.sessionId.value
            )
        )
    }

    @Test
    fun `loading a page of sessions costs three statements whatever the page size`() {
        // Arrange
        val venue = aVenue()
        val plan = aPlan(venue, seats("a1", "a2", "a3"))
        val event = anEvent()
        repeat(4) { aSession(event, venue, plan) }

        val smallPage = statementsPreparedBy { readPage(event.eventId, after = null, size = 2) }

        // Act
        val largePage = statementsPreparedBy { readPage(event.eventId, after = null, size = 4) }

        // Assert
        assertEquals(3, smallPage)
        assertEquals(3, largePage)
    }

    @Test
    fun `loading the seating plans of a venue costs two statements whatever the number of plans`() {
        // Arrange
        val venue = aVenue()
        repeat(3) { aPlan(venue) }

        // Act
        val statements =
            statementsPreparedBy { inTx { seatingPlanPort.findByVenue(venue.venueId, afterVersion = null, limit = 10) } }

        // Assert
        assertEquals(2, statements)
    }

    @Test
    fun `loading a session with its pricing costs two statements`() {
        // Arrange
        val venue = aVenue()
        val session = aSession(anEvent(), venue, aPlan(venue, seats("a1", "a2", "a3")))

        // Act
        val statements = statementsPreparedBy { inTx { sessionPort.findById(session.sessionId) } }

        // Assert
        assertEquals(2, statements)
    }

    private fun readPage(
        eventId: EventId,
        after: SessionPageKey?,
        size: Int = PAGE_SIZE
    ): List<Session> = inTx { sessionPort.findByEventAndStateAfter(eventId, SessionStatus.DRAFT, after, size) }

    private fun Session.pageKey() = SessionPageKey(startsAt, sessionId)

    private companion object {
        const val PAGE_SIZE = 2
    }
}
