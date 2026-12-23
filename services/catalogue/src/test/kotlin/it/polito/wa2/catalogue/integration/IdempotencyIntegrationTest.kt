package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.events.application.EventCommandService
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.NewEvent
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyPort
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyScope
import org.springframework.beans.factory.annotation.Autowired
import java.time.Instant
import java.time.temporal.ChronoUnit
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Tests idempotency keys on PostgreSQL (L11, L22). The primary key prevents
 * concurrent requests from recording two results for the same key.
 * Once committed, the stored result can be replayed.
 */
class IdempotencyIntegrationTest : PostgresIntegrationTest() {
    @Autowired
    private lateinit var eventCommands: EventCommandService

    @Autowired
    private lateinit var idempotencyPort: IdempotencyPort

    private val caller = Caller(organiser.value, false)
    private val details = NewEvent("Concert", "Idempotency test")

    @Test
    fun `concurrent requests with one key create a single event`() {
        // Arrange
        val key = UUID.randomUUID().toString()

        val outcomes = runConcurrently(8) { eventCommands.createEvent(caller, key, details) }

        // Act
        val executed = outcomes.mapNotNull { it.getOrNull() }.filter { !it.replayed }

        // Assert
        assertEquals(1, executed.size)
        val replays = outcomes.mapNotNull { it.getOrNull() }.filter { it.replayed }
        assertTrue(replays.all { it.value == executed.single().value })
        val failures = outcomes.mapNotNull { it.exceptionOrNull() }
        assertTrue(failures.all { it is IdempotencyKeyInProgressException }, "Unexpected failures: $failures")
        assertEquals(1, countRows("select count(*) from events where organiser_id = ?", caller.id))
        assertEquals(1, countRows("select count(*) from idempotency_records where caller_id = ?", caller.id))
    }

    @Test
    fun `a committed result is replayed to a later identical request`() {
        // Arrange
        val key = UUID.randomUUID().toString()
        val first = eventCommands.createEvent(caller, key, details)

        // Act
        val replay = eventCommands.createEvent(caller, key, details)

        // Assert
        assertFalse(first.replayed)
        assertTrue(replay.replayed)
        assertEquals(first.value, replay.value)
        assertEquals(1, countRows("select count(*) from events where organiser_id = ?", caller.id))
    }

    @Test
    fun `a committed key reused for a different request is rejected`() {
        // Arrange
        val key = UUID.randomUUID().toString()
        eventCommands.createEvent(caller, key, details)

        // Act
        val actionUnderTest: () -> Unit = {
            eventCommands.createEvent(caller, key, details.copy(title = "Another concert"))
        }

        // Assert
        assertFailsWith<IdempotencyKeyReusedException>(block = actionUnderTest)
    }

    @Test
    fun `an expired record is not replayed and is replaced by the new result`() {
        // Arrange
        val scope = aScope()
        insertRecord(scope, requestHash = "old-request", ageDays = 2)

        // Act
        val event = anUnsavedEvent()

        // Assert
        assertNull(inTx { idempotencyPort.findResult(scope, "old-request", oneDayAgo(), Event::class) })
        inTx { idempotencyPort.saveResult(scope, "new-request", event, oneDayAgo()) }

        assertEquals(event, inTx { idempotencyPort.findResult(scope, "new-request", oneDayAgo(), Event::class) })
        assertEquals(
            1,
            countRows("select count(*) from idempotency_records where idempotency_key = ?", scope.idempotencyKey),
        )
    }

    @Test
    fun `purge deletes the records older than the cutoff and keeps the recent ones`() {
        // Arrange
        val expired = aScope()
        val recent = aScope()
        insertRecord(expired, requestHash = "old-request", ageDays = 2)
        inTx { idempotencyPort.saveResult(recent, "new-request", anUnsavedEvent(), oneDayAgo()) }

        // Act
        inTx { idempotencyPort.purgeExpired(oneDayAgo()) }

        // Assert
        assertEquals(
            0,
            countRows("select count(*) from idempotency_records where idempotency_key = ?", expired.idempotencyKey),
        )
        assertEquals(
            1,
            countRows("select count(*) from idempotency_records where idempotency_key = ?", recent.idempotencyKey),
        )
    }

    private fun aScope() = IdempotencyScope(caller.id, "POST:/events", UUID.randomUUID().toString())

    private fun anUnsavedEvent() = Event.create(EventId(uniqueId("evt")), organiser, details)

    private fun oneDayAgo(): Instant = Instant.now().minus(1, ChronoUnit.DAYS)

    private fun insertRecord(
        scope: IdempotencyScope,
        requestHash: String,
        ageDays: Int,
    ) {
        jdbc.update(
            """
            insert into idempotency_records (caller_id, endpoint, idempotency_key, request_hash, response_body, created_at)
            values (?, ?, ?, ?, '{}', now() - make_interval(days => ?))
            """,
            scope.callerId,
            scope.operation,
            scope.idempotencyKey,
            requestHash,
            ageDays,
        )
    }

    private fun countRows(
        sql: String,
        argument: String,
    ): Long = jdbc.queryForObject(sql, Long::class.java, argument)!!
}
