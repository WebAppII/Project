package it.polito.wa2.catalogue.adapters.outbound.persistence.outbox

import it.polito.wa2.catalogue.application.ports.outbound.IdGenerator
import it.polito.wa2.catalogue.application.ports.outbound.OutboxStatus
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.domain.sessions.SessionId
import java.time.Clock
import java.time.Duration
import java.time.Instant
import java.time.ZoneOffset
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.mockito.kotlin.any
import org.mockito.kotlin.mock
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever

class JpaProvisioningOutboxAdapterTest {
    private val now = Instant.parse("2026-06-01T12:00:00Z")
    private val repository = mock<SpringDataOutboxRepository>()
    private val adapter = JpaProvisioningOutboxAdapter(
        repository,
        IdGenerator { "$it-1" },
        Clock.fixed(now, ZoneOffset.UTC),
        CatalogueProperties(
            CatalogueProperties.InventoryOrders("http://inventory"),
            provisioningWorker = CatalogueProperties.ProvisioningWorker(
                lease = Duration.ofSeconds(30),
                maxBackoff = Duration.ofSeconds(2)
            )
        )
    )

    @Test
    fun `enqueue creates new rows and resets previous failures`() {
        whenever(repository.findBySessionId("new-session")).thenReturn(null)
        whenever(repository.saveAndFlush(any())).thenAnswer { it.getArgument(0) }
        adapter.enqueuePending(SessionId("new-session"))
        val inserted = org.mockito.kotlin.argumentCaptor<SessionProvisioningOutboxEntity>()
        verify(repository).saveAndFlush(inserted.capture())
        assertEquals("out-1", inserted.firstValue.outboxId)
        assertEquals("new-session", inserted.firstValue.sessionId)
        assertEquals(OutboxStatus.PENDING, inserted.firstValue.status)
        assertEquals(0, inserted.firstValue.attemptCount)
        assertEquals(now, inserted.firstValue.nextAttemptAt)
        assertEquals(now, inserted.firstValue.createdAt)

        val previous = row().apply {
            status = OutboxStatus.FAILED
            attemptCount = 5
            lastError = "previous error"
        }
        whenever(repository.findBySessionId("retry-session")).thenReturn(previous)
        adapter.enqueuePending(SessionId("retry-session"))
        assertEquals(OutboxStatus.PENDING, previous.status)
        assertEquals(0, previous.attemptCount)
        assertNull(previous.lastError)
        assertEquals(now, previous.updatedAt)
    }

    @Test
    fun `claim handles empty pending queues and returns leased tasks including expired workers`() {
        whenever(repository.findNextPendingForUpdateSkipLocked()).thenReturn(null)
        assertNull(adapter.claimNextPending())

        val pending = row()
        whenever(repository.findNextPendingForUpdateSkipLocked()).thenReturn(pending)
        whenever(repository.saveAndFlush(any())).thenAnswer { it.getArgument(0) }
        val claimed = adapter.claimNextPending()
        assertEquals("out-1", claimed?.outboxId)
        assertEquals(SessionId("session-1"), claimed?.sessionId)
        assertEquals(OutboxStatus.IN_PROGRESS, pending.status)
        assertEquals(now.plusSeconds(30), pending.nextAttemptAt)

        val interrupted = row().apply {
            status = OutboxStatus.IN_PROGRESS
            attemptCount = 2
        }
        whenever(repository.findNextPendingForUpdateSkipLocked()).thenReturn(interrupted)
        val reclaimed = adapter.claimNextPending()
        assertEquals(3, reclaimed?.attemptCount)
        assertEquals(
            "Lease expired: previous provisioning attempt was interrupted",
            interrupted.lastError
        )
        assertEquals(now.plusSeconds(30), interrupted.nextAttemptAt)
    }

    @Test
    fun `completion and failure handle missing records retries and terminal failures`() {
        whenever(repository.findById("missing")).thenReturn(Optional.empty())
        adapter.markCompleted("missing")
        assertEquals(OutboxStatus.FAILED, adapter.recordFailure("missing", "no row", 3))

        val completed = row().apply { lastError = "old" }
        whenever(repository.findById("done")).thenReturn(Optional.of(completed))
        whenever(repository.saveAndFlush(any())).thenAnswer { it.getArgument(0) }
        adapter.markCompleted("done")
        assertEquals(OutboxStatus.COMPLETED, completed.status)
        assertNull(completed.lastError)
        assertEquals(now, completed.updatedAt)

        val retry = row().apply { attemptCount = 0 }
        whenever(repository.findById("retry")).thenReturn(Optional.of(retry))
        assertEquals(OutboxStatus.PENDING, adapter.recordFailure("retry", "x".repeat(1200), 3))
        assertEquals(1, retry.attemptCount)
        assertEquals(1000, retry.lastError?.length)
        assertTrue(retry.nextAttemptAt >= now && retry.nextAttemptAt <= now.plusSeconds(2))

        val terminal = row().apply { attemptCount = 2 }
        whenever(repository.findById("terminal")).thenReturn(Optional.of(terminal))
        assertEquals(OutboxStatus.FAILED, adapter.recordFailure("terminal", "last attempt", 3))
        assertEquals(OutboxStatus.FAILED, terminal.status)
        assertEquals(now, terminal.nextAttemptAt)
    }

    @Test
    fun `outbox entity stores its complete persistent state`() {
        val entity = row()
        assertEquals("out-1", entity.outboxId)
        assertEquals("session-1", entity.sessionId)
        assertEquals(OutboxStatus.PENDING, entity.status)
        assertEquals(0, entity.attemptCount)
        assertEquals(now, entity.nextAttemptAt)
        assertNull(entity.lastError)
        assertEquals(now, entity.createdAt)
        assertEquals(now, entity.updatedAt)
    }

    private fun row() = SessionProvisioningOutboxEntity(
        outboxId = "out-1",
        sessionId = "session-1",
        status = OutboxStatus.PENDING,
        attemptCount = 0,
        nextAttemptAt = now,
        createdAt = now,
        updatedAt = now
    )
}
