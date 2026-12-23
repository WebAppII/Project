package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.sessions.application.ports.OutboxStatus
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxPort
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxTask
import it.polito.wa2.catalogue.sessions.domain.SessionId
import java.sql.Timestamp
import java.time.Instant
import java.util.concurrent.Callable
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.jupiter.api.BeforeEach
import org.springframework.beans.factory.annotation.Autowired

/**
 * The provisioning outbox on PostgreSQL: `FOR UPDATE SKIP LOCKED`, worker leases and retry times.
 * None of this can be observed with a mocked Spring Data repository (L19, L22 slide 53).
 */
class ProvisioningOutboxIntegrationTest : PostgresIntegrationTest() {

    @Autowired
    private lateinit var outboxPort: ProvisioningOutboxPort

    /** The claim query picks any due task of the table, so each test starts from an empty outbox. */
    @BeforeEach
    fun emptyOutbox() {
        jdbc.update("delete from session_provisioning_outbox")
    }

    @Test
    fun `a task locked by one worker is skipped by another worker instead of blocking it`() {
        // Arrange
        val sessions = dueTasks(2)
        val firstClaimed = CountDownLatch(1)
        val releaseFirst = CountDownLatch(1)
        val pool = Executors.newFixedThreadPool(2)

        try {

            // Act
            val firstWorker = pool.submit(Callable {
                inTx {
                    val task = outboxPort.claimNextPending()
                    firstClaimed.countDown()
                    releaseFirst.await(10, TimeUnit.SECONDS)
                    task
                }
            })
            assertTrue(firstClaimed.await(10, TimeUnit.SECONDS))

            // Without SKIP LOCKED the second worker would wait for the first one's row lock: the timeout fails it
            val second = pool.submit(Callable { inTx { outboxPort.claimNextPending() } }).get(5, TimeUnit.SECONDS)
            releaseFirst.countDown()
            val first = firstWorker.get(10, TimeUnit.SECONDS)

            // Assert
            assertEquals(sessions.toSet(), setOf(first?.sessionId, second?.sessionId))
        } finally {
            releaseFirst.countDown()
            pool.shutdownNow()
        }
    }

    @Test
    fun `concurrent workers draining the outbox claim every task exactly once`() {
        // Arrange
        val sessions = dueTasks(20)

        val claimsPerWorker = runConcurrently(4) {
            generateSequence { inTx { outboxPort.claimNextPending() } }.map { it.sessionId }.toList()
        }

        // Act
        val claims = claimsPerWorker.flatMap { it.getOrThrow() }

        // Assert
        assertEquals(20, claims.size)
        assertEquals(sessions.toSet(), claims.toSet())
    }

    @Test
    fun `a claimed task is not handed out again while its lease is valid`() {
        // Arrange
        dueTasks(1)
        inTx { outboxPort.claimNextPending() }

        // Act
        val again = inTx { outboxPort.claimNextPending() }

        // Assert
        assertNull(again)
    }

    @Test
    fun `a task whose lease expired is reclaimed and its lost attempt is counted`() {
        // Arrange
        dueTasks(1)
        val firstClaim = assertNotNull(inTx { outboxPort.claimNextPending() })
        // The worker that claimed it crashed: its lease runs out
        makeDue(firstClaim)

        // Act
        val reclaimed = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertEquals(firstClaim.outboxId, reclaimed.outboxId)
        assertEquals(1, reclaimed.attemptCount)
        assertEquals(
            "Lease expired: previous provisioning attempt was interrupted",
            jdbc.queryForObject(
                "select last_error from session_provisioning_outbox where outbox_id = ?",
                String::class.java,
                reclaimed.outboxId
            )
        )
    }

    @Test
    fun `a task waiting for its retry time is not claimed`() {
        // Arrange
        val session = dueTasks(1).single()
        jdbc.update(
            "update session_provisioning_outbox set next_attempt_at = now() + interval '1 hour' where session_id = ?",
            session.value
        )

        // Act
        val claimed = inTx { outboxPort.claimNextPending() }

        // Assert
        assertNull(claimed)
    }

    @Test
    fun `enqueueing a failed session again resets its single outbox row`() {
        // Arrange
        val session = dueTasks(1).single()

        // Act
        val task = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertEquals(OutboxStatus.FAILED, inTx { outboxPort.recordFailure(task, "inventory down", 1) })

        inTx { outboxPort.enqueuePending(session, "req-retry") }

        val rows = jdbc.queryForList(
            "select status, attempt_count, last_error from session_provisioning_outbox where session_id = ?",
            session.value
        )
        assertEquals(listOf(mapOf("status" to "PENDING", "attempt_count" to 0, "last_error" to null)), rows)
    }

    @Test
    fun `a claimed task carries the correlation id of the request that enqueued it`() {
        // Arrange
        val session = dueTasks(1).single()

        // Act
        val task = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertEquals("req-${session.value}", task.correlationId)
        assertEquals("req-${session.value}", correlationIdOf(session))
    }

    @Test
    fun `a task retried after a failure keeps its correlation id`() {
        // Arrange
        val session = dueTasks(1).single()

        // Act
        val first = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertEquals(OutboxStatus.PENDING, inTx { outboxPort.recordFailure(first, "inventory down", 3) })
        makeDue(first)

        val retried = assertNotNull(inTx { outboxPort.claimNextPending() })

        assertEquals(first.outboxId, retried.outboxId)
        assertEquals("req-${session.value}", retried.correlationId)
    }

    @Test
    fun `a task reclaimed after its lease expired keeps its correlation id`() {
        // Arrange
        val session = dueTasks(1).single()
        val first = assertNotNull(inTx { outboxPort.claimNextPending() })
        makeDue(first)

        // Act
        val reclaimed = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertEquals("req-${session.value}", reclaimed.correlationId)
    }

    @Test
    fun `enqueueing a session again records the correlation id of the new request`() {
        // Arrange
        val session = dueTasks(1).single()
        val task = assertNotNull(inTx { outboxPort.claimNextPending() })
        inTx { outboxPort.recordFailure(task, "inventory down", 1) }

        // Act
        inTx { outboxPort.enqueuePending(session, "req-second-publication") }

        // Assert
        assertEquals("req-second-publication", correlationIdOf(session))
    }

    @Test
    fun `a task written before correlation ids were recorded is claimed without one`() {
        // Arrange
        val session = dueTasks(1).single()
        jdbc.update("update session_provisioning_outbox set correlation_id = null where session_id = ?", session.value)

        // Act
        val task = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertNull(task.correlationId)
    }

    @Test
    fun `completing a claimed task marks it completed and clears its error`() {
        // Arrange
        dueTasks(1)
        val task = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Act
        inTx { outboxPort.markCompleted(task) }

        // Assert
        assertEquals(
            mapOf("status" to "COMPLETED", "last_error" to null),
            jdbc.queryForMap(
                "select status, last_error from session_provisioning_outbox where outbox_id = ?",
                task.outboxId
            )
        )
    }

    @Test
    fun `a failed attempt below the limit is retried later with a bounded backoff and a truncated error`() {
        // Arrange
        dueTasks(1)
        val task = assertNotNull(inTx { outboxPort.claimNextPending() })
        val failedAt = Instant.now()

        // Act
        val status = inTx { outboxPort.recordFailure(task, "x".repeat(1200), 3) }

        // Assert
        assertEquals(OutboxStatus.PENDING, status)
        val row = jdbc.queryForMap(
            "select attempt_count, length(last_error) as error_length, next_attempt_at " +
                "from session_provisioning_outbox where outbox_id = ?",
            task.outboxId
        )
        assertEquals(1, row["attempt_count"])
        assertEquals(1000, row["error_length"])
        // First retry: full jitter in [0, 2 s] (1 s * 2^1, below the 60 s cap)
        val nextAttempt = (row["next_attempt_at"] as Timestamp).toInstant()
        assertTrue(!nextAttempt.isBefore(failedAt.minusMillis(1)) && !nextAttempt.isAfter(Instant.now().plusSeconds(2)))
    }

    @Test
    fun `outcomes recorded for an unknown task change nothing and report the claim as lost`() {
        // Arrange
        val unknown = uniqueId("out")
        val task = ProvisioningOutboxTask(unknown, SessionId("ses-unknown"), 0, null, claimGeneration = 1)

        // Act
        val completed = inTx { outboxPort.markCompleted(task) }
        val status = inTx { outboxPort.recordFailure(task, "no row", 3) }

        // Assert
        assertFalse(completed)
        assertNull(status)
        assertEquals(
            0L,
            jdbc.queryForObject(
                "select count(*) from session_provisioning_outbox where outbox_id = ?",
                Long::class.java,
                unknown
            )
        )
    }

    @Test
    fun `every claim of a task gets a new generation`() {
        // Arrange
        dueTasks(1)
        val first = assertNotNull(inTx { outboxPort.claimNextPending() })
        makeDue(first)

        // Act
        val reclaimed = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Assert
        assertEquals(first.claimGeneration + 1, reclaimed.claimGeneration)
        assertEquals(reclaimed.claimGeneration, rowOf(reclaimed)["claim_generation"])
    }

    @Test
    fun `a worker whose lease expired cannot overwrite the outcome of the worker that took the task over`() {
        // Arrange: worker A claims the task, its lease expires during the call, worker B claims it and succeeds
        dueTasks(1)
        val workerA = assertNotNull(inTx { outboxPort.claimNextPending() })
        makeDue(workerA)
        val workerB = assertNotNull(inTx { outboxPort.claimNextPending() })
        assertTrue(inTx { outboxPort.markCompleted(workerB) })
        val completedRow = rowOf(workerB)

        // Act: worker A finally gets its answer and tries to record a failure, then a success
        val failure = inTx { outboxPort.recordFailure(workerA, "inventory timed out", 1) }
        val success = inTx { outboxPort.markCompleted(workerA) }

        // Assert
        assertNull(failure)
        assertFalse(success)
        assertEquals("COMPLETED", completedRow["status"])
        assertEquals(completedRow, rowOf(workerB))
    }

    @Test
    fun `a worker whose lease expired cannot complete a task the new owner is still processing`() {
        // Arrange
        dueTasks(1)
        val workerA = assertNotNull(inTx { outboxPort.claimNextPending() })
        makeDue(workerA)
        val workerB = assertNotNull(inTx { outboxPort.claimNextPending() })

        // Act
        val staleCompletion = inTx { outboxPort.markCompleted(workerA) }

        // Assert: the task still belongs to worker B, which can record its own outcome
        assertFalse(staleCompletion)
        assertEquals("IN_PROGRESS", rowOf(workerB)["status"])
        assertEquals(OutboxStatus.PENDING, inTx { outboxPort.recordFailure(workerB, "inventory down", 3) })
        assertEquals(2, rowOf(workerB)["attempt_count"])
    }

    /** The columns of the outbox row of [task] that an outcome changes. */
    private fun rowOf(task: ProvisioningOutboxTask): Map<String, Any?> =
        jdbc.queryForMap(
            "select status, attempt_count, last_error, claim_generation, next_attempt_at " +
                "from session_provisioning_outbox where outbox_id = ?",
            task.outboxId
        )

    /** Creates [count] sessions, each with a due provisioning task, and returns their ids. */
    private fun dueTasks(count: Int): List<SessionId> {
        val venue = aVenue()
        val plan = aPlan(venue)
        val event = anEvent()
        return List(count) {
            val sessionId = aSession(event, venue, plan).sessionId
            inTx { outboxPort.enqueuePending(sessionId, "req-${sessionId.value}") }
            // The claim compares next_attempt_at with the database clock: moving it into the past keeps the
            // tests independent of any drift between the JVM clock and the clock of the Docker VM
            jdbc.update(
                "update session_provisioning_outbox set next_attempt_at = now() - interval '1 second' where session_id = ?",
                sessionId.value
            )
            sessionId
        }
    }

    private fun correlationIdOf(session: SessionId): String? =
        jdbc.queryForObject(
            "select correlation_id from session_provisioning_outbox where session_id = ?",
            String::class.java,
            session.value
        )

    private fun makeDue(task: ProvisioningOutboxTask) {
        jdbc.update(
            "update session_provisioning_outbox set next_attempt_at = now() - interval '1 second' where outbox_id = ?",
            task.outboxId
        )
    }
}
