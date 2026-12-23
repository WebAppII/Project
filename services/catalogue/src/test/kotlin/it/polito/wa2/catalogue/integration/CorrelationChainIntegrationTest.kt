package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.sessions.application.SessionProvisioningService
import it.polito.wa2.catalogue.sessions.application.SessionPublicationService
import it.polito.wa2.catalogue.sessions.application.ports.InventoryProvisioningPort
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import org.junit.jupiter.api.BeforeEach
import org.mockito.kotlin.any
import org.mockito.kotlin.doAnswer
import org.mockito.kotlin.doThrow
import org.mockito.kotlin.reset
import org.mockito.kotlin.whenever
import org.slf4j.MDC
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.test.context.bean.override.mockito.MockitoBean

/**
 * The correlation id of a publication request across the asynchronous hop, on a real PostgreSQL (L22):
 * publication, outbox row, worker, call to Inventory & Orders. Only the port to Inventory is replaced, to
 * observe the id in force when it is called; the HTTP client copies that id onto the call, as
 * InventoryOrdersClientConfigTest shows, and the controller hands it to the publication, as
 * SessionControllerWebTest shows.
 */
class CorrelationChainIntegrationTest : PostgresIntegrationTest() {
    @Autowired
    private lateinit var publications: SessionPublicationService

    @Autowired
    private lateinit var provisioning: SessionProvisioningService

    @MockitoBean
    private lateinit var inventory: InventoryProvisioningPort

    /** Correlation id in force at each call to Inventory & Orders. */
    private val idsSeenByInventory = mutableListOf<String?>()

    /** The worker claims any due task: each test starts from an empty outbox. */
    @BeforeEach
    fun emptyOutbox() {
        jdbc.update("delete from session_provisioning_outbox")
        reset(inventory)
        doAnswer { idsSeenByInventory.add(MDC.get("requestId")) }
            .whenever(inventory).provisionSessionInventory(any(), any())
    }

    @Test
    fun `the publication request id reaches the call to Inventory through the outbox`() {
        // Arrange
        val session = aPublishableSession()

        publish(session, "req-publish-chain")

        // Act
        provisioning.processPendingTasks()

        // Assert
        assertEquals(listOf<String?>("req-publish-chain"), idsSeenByInventory)
        assertEquals(SessionStatus.READY, inTx { sessionPort.findById(session) }?.state)
        // The worker does not leave the id on its thread
        assertNull(MDC.get("requestId"))
    }

    @Test
    fun `every retry of the provisioning calls Inventory under the publication request id`() {
        // Arrange
        val session = aPublishableSession()
        publish(session, "req-publish-retried")
        doThrow(IllegalStateException("inventory unavailable"))
            .doAnswer { idsSeenByInventory.add(MDC.get("requestId")) }
            .whenever(inventory).provisionSessionInventory(any(), any())

        provisioning.processPendingTasks()
        // The failed attempt is retried after its backoff: make it due now
        jdbc.update(
            "update session_provisioning_outbox set next_attempt_at = now() - interval '1 second' where session_id = ?",
            session.value,
        )

        // Act
        provisioning.processPendingTasks()

        // Assert
        assertEquals(listOf<String?>("req-publish-retried"), idsSeenByInventory)
        assertEquals(SessionStatus.READY, inTx { sessionPort.findById(session) }?.state)
    }

    private fun aPublishableSession(): SessionId {
        val venue = aVenue()
        return aSession(anEvent(), venue, aPlan(venue)).sessionId
    }

    private fun publish(
        session: SessionId,
        requestId: String,
    ) {
        publications.publishSession(
            caller = Caller(id = organiser.value, isAdmin = false),
            sessionId = session,
            rawIdempotencyKey = UUID.randomUUID().toString(),
            expectedVersion = inTx { sessionPort.findById(session) }!!.version,
            correlationId = requestId,
        )
    }
}
