package it.polito.wa2.catalogue.sessions.adapters.scheduling

import ch.qos.logback.classic.Level
import ch.qos.logback.classic.Logger
import ch.qos.logback.classic.spi.ILoggingEvent
import ch.qos.logback.core.read.ListAppender
import it.polito.wa2.catalogue.common.adapters.scheduling.SCHEDULED_RUN_LOGGER
import it.polito.wa2.catalogue.sessions.application.SessionProvisioningService
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.mockito.kotlin.doAnswer
import org.mockito.kotlin.doThrow
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import org.slf4j.LoggerFactory
import org.slf4j.MDC

/** The polling of the provisioning outbox is traceable before any task is claimed (L02, L06, L13). */
class SessionProvisioningSchedulerTest {
    private val provisioning = mock<SessionProvisioningService>()
    private val scheduler = SessionProvisioningScheduler(provisioning)

    /** Correlation ids seen by the polling pass, one per run. */
    private val idsSeenByPolling = mutableListOf<String?>()

    @AfterTest
    fun clearMdc() = MDC.clear()

    private fun pollingRecordsIds() =
        doAnswer { idsSeenByPolling.add(MDC.get("requestId")) }.whenever(provisioning).processPendingTasks()

    private fun pollingFails() = doThrow(IllegalStateException("database down")).whenever(provisioning).processPendingTasks()

    @Test
    fun `a polling pass runs under its own correlation id`() {
        // Arrange
        pollingRecordsIds()

        // Act
        scheduler.triggerProvisioningPoll()

        val id = assertNotNull(idsSeenByPolling.single())

        // Assert
        assertTrue(id.matches(Regex("provisioning-[0-9a-f-]{36}")), "unexpected id $id")
    }

    @Test
    fun `every polling pass gets a new correlation id`() {
        // Arrange
        pollingRecordsIds()
        scheduler.triggerProvisioningPoll()

        // Act
        scheduler.triggerProvisioningPoll()

        // Assert
        assertEquals(2, idsSeenByPolling.size)
        assertNotEquals(idsSeenByPolling[0], idsSeenByPolling[1])
    }

    @Test
    fun `a polling failure before any task is logged once at ERROR with the id of the run`() {
        // Arrange: e.g. the claim query fails because the database is unreachable
        pollingFails()
        val records = ListAppender<ILoggingEvent>().apply { start() }
        val logger = LoggerFactory.getLogger(SCHEDULED_RUN_LOGGER) as Logger
        logger.addAppender(records)

        // Act
        try {
            // Not rethrown: the scheduler would log it again, without the id
            scheduler.triggerProvisioningPoll()
        } finally {
            logger.detachAppender(records)
        }

        val failure = records.list.single()

        // Assert
        assertEquals(Level.ERROR, failure.level)
        assertEquals("database down", failure.throwableProxy.message)
        val id = assertNotNull(failure.mdcPropertyMap["requestId"])
        assertTrue(id.startsWith("provisioning-"), "unexpected id $id")
    }

    @Test
    fun `the correlation id of the run is removed once the run is over, even when it fails`() {
        // Arrange
        pollingFails()

        // Act
        scheduler.triggerProvisioningPoll()

        // Assert
        assertNull(MDC.get("requestId"))
    }
}
