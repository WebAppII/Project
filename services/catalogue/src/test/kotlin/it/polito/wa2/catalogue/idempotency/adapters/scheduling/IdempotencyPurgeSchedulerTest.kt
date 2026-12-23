package it.polito.wa2.catalogue.idempotency.adapters.scheduling

import ch.qos.logback.classic.Level
import ch.qos.logback.classic.Logger
import ch.qos.logback.classic.spi.ILoggingEvent
import ch.qos.logback.core.read.ListAppender
import it.polito.wa2.catalogue.common.adapters.scheduling.SCHEDULED_RUN_LOGGER
import it.polito.wa2.catalogue.idempotency.application.IdempotencyRetentionService
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.mockito.kotlin.doAnswer
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import org.slf4j.LoggerFactory
import org.slf4j.MDC

/** Every purge run is traceable on its own: a fresh correlation id per run, never left on the thread (L02, L06). */
class IdempotencyPurgeSchedulerTest {
    private val retention = mock<IdempotencyRetentionService>()
    private val scheduler = IdempotencyPurgeScheduler(retention)

    /** Correlation ids seen by the purge, one per run. */
    private val idsSeenByPurge = mutableListOf<String?>()

    init {
        doAnswer { idsSeenByPurge.add(MDC.get("requestId")) }.whenever(retention).purgeExpired()
    }

    @AfterTest
    fun clearMdc() = MDC.clear()

    @Test
    fun `a purge runs under its own correlation id`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        scheduler.triggerPurge()

        val id = assertNotNull(idsSeenByPurge.single())

        // Assert
        assertTrue(id.matches(Regex("purge-[0-9a-f-]{36}")), "unexpected id $id")
        // The same characters CorrelationIdFilter accepts, so the id can travel on an outbound call unchanged
        assertTrue(id.matches(Regex("[A-Za-z0-9._-]{1,128}")))
    }

    @Test
    fun `every run gets a new correlation id`() {
        // Arrange
        scheduler.triggerPurge()

        // Act
        scheduler.triggerPurge()

        // Assert
        assertEquals(2, idsSeenByPurge.size)
        assertNotEquals(idsSeenByPurge[0], idsSeenByPurge[1])
    }

    @Test
    fun `the correlation id is removed once the run is over`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        scheduler.triggerPurge()

        // Assert
        assertNull(MDC.get("requestId"))
    }

    @Test
    fun `a failed run is logged once at ERROR with its correlation id and the run is not rethrown`() {
        // Arrange
        whenever(retention.purgeExpired()).thenThrow(IllegalStateException("database down"))
        val records = ListAppender<ILoggingEvent>().apply { start() }
        val logger = LoggerFactory.getLogger(SCHEDULED_RUN_LOGGER) as Logger
        logger.addAppender(records)

        // Act
        try {
            // Not rethrown: the scheduler would log it again, without the id
            scheduler.triggerPurge()
        } finally {
            logger.detachAppender(records)
        }

        val failure = records.list.single()

        // Assert
        assertEquals(Level.ERROR, failure.level)
        assertEquals("database down", failure.throwableProxy.message)
        val id = assertNotNull(failure.mdcPropertyMap["requestId"])
        assertTrue(id.startsWith("purge-"), "unexpected id $id")
    }

    @Test
    fun `the correlation id is removed even when the run fails`() {
        // Arrange
        whenever(retention.purgeExpired()).thenThrow(IllegalStateException("database down"))

        // Act
        scheduler.triggerPurge()

        // Assert
        assertNull(MDC.get("requestId"))
    }

    @Test
    fun `a correlation id already on the thread is restored after the run`() {
        // Arrange
        MDC.put("requestId", "outer-id")

        // Act
        scheduler.triggerPurge()

        // Assert
        assertNotEquals("outer-id", idsSeenByPurge.single())
        assertEquals("outer-id", MDC.get("requestId"))
    }
}
