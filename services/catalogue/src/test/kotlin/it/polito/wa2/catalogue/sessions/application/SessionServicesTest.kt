package it.polito.wa2.catalogue.sessions.application

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.restoredWith
import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.application.ForbiddenOperationException
import it.polito.wa2.catalogue.common.application.KEY
import it.polito.wa2.catalogue.common.application.administrator
import it.polito.wa2.catalogue.common.application.commandRunner
import it.polito.wa2.catalogue.common.application.configuration
import it.polito.wa2.catalogue.common.application.createdIds
import it.polito.wa2.catalogue.common.application.draftSession
import it.polito.wa2.catalogue.common.application.event
import it.polito.wa2.catalogue.common.application.eventId
import it.polito.wa2.catalogue.common.application.fixedClock
import it.polito.wa2.catalogue.common.application.inTransaction
import it.polito.wa2.catalogue.common.application.organiser
import it.polito.wa2.catalogue.common.application.owner
import it.polito.wa2.catalogue.common.application.plan
import it.polito.wa2.catalogue.common.application.planId
import it.polito.wa2.catalogue.common.application.properties
import it.polito.wa2.catalogue.common.application.seat
import it.polito.wa2.catalogue.common.application.sessionId
import it.polito.wa2.catalogue.common.application.stranger
import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.application.venueId
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.DomainValidationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.EventNotFoundException
import it.polito.wa2.catalogue.events.domain.EventNotPublishedException
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyRetentionService
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyPort
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.sessions.application.ports.InventoryProvisioningPort
import it.polito.wa2.catalogue.sessions.application.ports.OutboxStatus
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxPort
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningOutboxTask
import it.polito.wa2.catalogue.sessions.application.ports.ProvisioningRejectedException
import it.polito.wa2.catalogue.sessions.application.ports.SessionPort
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotEditableException
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.sessions.domain.SessionPageKey
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import it.polito.wa2.catalogue.sessions.domain.SessionValidationException
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import ch.qos.logback.classic.Level
import ch.qos.logback.classic.Logger
import ch.qos.logback.classic.spi.ILoggingEvent
import ch.qos.logback.core.read.ListAppender
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import org.junit.jupiter.api.Nested
import org.mockito.kotlin.any
import org.mockito.kotlin.anyOrNull
import org.mockito.kotlin.doAnswer
import org.mockito.kotlin.argumentCaptor
import org.mockito.kotlin.doThrow
import org.mockito.kotlin.eq
import org.mockito.kotlin.mock
import org.mockito.kotlin.never
import org.mockito.kotlin.times
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever
import org.slf4j.LoggerFactory
import org.slf4j.MDC
import org.springframework.transaction.PlatformTransactionManager
import org.springframework.transaction.TransactionDefinition
import org.springframework.transaction.support.SimpleTransactionStatus

/**
 * Use cases of sessions (L21 Part 02): creation and replacement, publication, background provisioning and
 * public queries. One behaviour per test; queries of the ports are stubbed and only the commands that are the
 * point of a test are verified.
 */
class SessionServicesTest {
    private val provisioningSession = draftSession.restoredWith(state = SessionStatus.PROVISIONING)

    // ---------------------------------------------------------------- creation and replacement

    @Nested
    inner class Commands {
        private val sessions =
            mock<SessionPort>().also {
                whenever(it.create(any())).thenAnswer { call -> call.getArgument(0) }
                whenever(it.save(any())).thenAnswer { call -> call.getArgument(0) }
                whenever(it.findById(sessionId)).thenReturn(draftSession)
            }
        private val events = mock<EventPort>().also { whenever(it.findById(eventId)).thenReturn(event) }
        private val venues = mock<VenuePort>().also { whenever(it.findById(venueId)).thenReturn(venue) }
        private val plans = mock<SeatingPlanPort>().also { whenever(it.findById(planId)).thenReturn(plan) }
        private val service = SessionCommandService(sessions, events, venues, plans, createdIds, commandRunner())
        private val foreignVenue = venue.copy(organiserId = OrganiserId("other"))

        private fun create(
            caller: Caller = owner,
            event: EventId = eventId,
        ) = inTransaction { service.createSession(caller, event, KEY, configuration) }

        @Test
        fun `a created session gets a generated id`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = create().value.sessionId

            // Assert
            assertEquals(SessionId("ses-created"), actualValue)
        }

        @Test
        fun `a session created by an administrator belongs to the organiser of the event`() {
            // Arrange
            whenever(venues.findById(venueId)).thenReturn(foreignVenue)

            // Act
            val actualValue = create(administrator).value.organiserId

            // Assert
            assertEquals(organiser, actualValue)
        }

        @Test
        fun `another organiser cannot create a session of a published event`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { create(stranger) }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }

        @Test
        fun `to another organiser an event that is not published does not exist`() {
            // Arrange
            val draftEvent = event.copy(details = event.details.copy(publicationState = EventPublicationState.DRAFT))
            whenever(events.findById(eventId)).thenReturn(draftEvent)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { create(stranger) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `an organiser cannot schedule a session in the venue of another organiser`() {
            // Arrange
            whenever(venues.findById(venueId)).thenReturn(foreignVenue)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { create() }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }

        @Test
        fun `a session of an unknown event is not found`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { create(event = EventId("missing")) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `a session in an unknown venue is invalid`() {
            // Arrange
            whenever(venues.findById(venueId)).thenReturn(null)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { create() }

            // Assert
            assertFailsWith<DomainValidationException>(block = actionUnderTest)
        }

        @Test
        fun `a session with an unknown seating plan is invalid`() {
            // Arrange
            whenever(plans.findById(planId)).thenReturn(null)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { create() }

            // Assert
            assertFailsWith<DomainValidationException>(block = actionUnderTest)
        }

        @Test
        fun `replacing a session with the same configuration keeps it`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = service.replaceSession(owner, sessionId, 1, configuration)

            // Assert
            assertEquals(draftSession, actualValue)
        }

        @Test
        fun `replacing an unknown session is not found`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actionUnderTest: () -> Unit = {
                service.replaceSession(owner, SessionId("missing"), 1, configuration)
            }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `to another organiser a draft session does not exist`() {
            // Arrange (inline inputs or shared fixtures)

            // Checked before the version: a 412 would reveal the private session as well

            // Act
            val actionUnderTest: () -> Unit = { service.replaceSession(stranger, sessionId, 99, configuration) }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
            verify(sessions, never()).save(any())
        }

        @Test
        fun `another organiser cannot replace a public session`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(draftSession.restoredWith(state = SessionStatus.READY))
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceSession(stranger, sessionId, 1, configuration) }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }

        @Test
        fun `the owner replaces a session without the event being looked up`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            service.replaceSession(owner, sessionId, 1, configuration)

            // Assert
            verify(events, never()).findPublicationState(any())
        }

        @Test
        fun `an administrator can replace the draft session of anyone`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = service.replaceSession(administrator, sessionId, 1, configuration)

            // Assert
            assertEquals(draftSession, actualValue)
        }

        @Test
        fun `replacing a session from a stale version is refused`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceSession(owner, sessionId, 2, configuration) }

            // Assert
            assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
        }

        @Test
        fun `a session that left the draft state cannot be replaced`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(draftSession.restoredWith(state = SessionStatus.READY))

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceSession(owner, sessionId, 1, configuration) }

            // Assert
            assertFailsWith<SessionNotEditableException>(block = actionUnderTest)
        }

        @Test
        fun `replacing a session with an unknown seating plan is invalid`() {
            // Arrange
            whenever(plans.findById(planId)).thenReturn(null)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.replaceSession(owner, sessionId, 1, configuration) }

            // Assert
            assertFailsWith<DomainValidationException>(block = actionUnderTest)
        }
    }

    // ---------------------------------------------------------------- publication

    @Nested
    inner class Publication {
        private val sessions =
            mock<SessionPort>().also {
                whenever(it.findById(sessionId)).thenReturn(draftSession)
                whenever(it.save(any())).thenAnswer { call -> call.getArgument(0) }
            }
        private val events =
            mock<EventPort>().also {
                whenever(it.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
            }
        private val plans = mock<SeatingPlanPort>().also { whenever(it.findSeats(planId)).thenReturn(listOf(seat)) }
        private val outbox = mock<ProvisioningOutboxPort>()
        private val idempotency = mock<IdempotencyPort>()
        private val service =
            SessionPublicationService(
                sessions,
                events,
                plans,
                outbox,
                idempotency,
                IdempotencyRetentionService(idempotency, fixedClock, properties),
                commandRunner(idempotency),
            )

        private fun publish(
            version: Long = 1,
            caller: Caller = owner,
            session: SessionId = sessionId,
        ) = inTransaction { service.publishSession(caller, session, KEY, version, REQUEST_ID) }

        private fun storedSession(session: Session) = whenever(sessions.findById(sessionId)).thenReturn(session)

        @Test
        fun `publishing a draft session starts its provisioning`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val published = publish()

            // Assert
            assertEquals(SessionStatus.PROVISIONING, published.value.state)
            assertFalse(published.replayed)
            verify(outbox).enqueuePending(sessionId, REQUEST_ID)
        }

        @Test
        fun `a publication already recorded under the key is replayed without any check`() {
            // Arrange
            whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(provisioningSession)

            // Act
            val replay = publish(version = -1)

            // Assert
            assertTrue(replay.replayed)
            assertSame(provisioningSession, replay.value)
            verify(outbox, never()).enqueuePending(any(), anyOrNull())
        }

        @Test
        fun `publishing an unknown session is not found`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish(session = SessionId("missing")) }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `to another organiser a draft session does not exist`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actionUnderTest: () -> Unit = { publish(caller = stranger) }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
            verify(outbox, never()).enqueuePending(any(), anyOrNull())
        }

        @Test
        fun `another organiser cannot publish a public session`() {
            // Arrange
            storedSession(draftSession.restoredWith(state = SessionStatus.READY))

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish(caller = stranger) }

            // Assert
            assertFailsWith<ForbiddenOperationException>(block = actionUnderTest)
        }

        @Test
        fun `publishing from a stale version is refused`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish(version = 2) }

            // Assert
            assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
        }

        @Test
        fun `a session whose event does not exist cannot be published`() {
            // Arrange
            whenever(events.findPublicationState(eventId)).thenReturn(null)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<SessionValidationException>(block = actionUnderTest)
        }

        @Test
        fun `a session of an event still in draft cannot be published`() {
            // Arrange
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.DRAFT)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<EventNotPublishedException>(block = actionUnderTest)
        }

        @Test
        fun `a session without price tiers cannot be published`() {
            // Arrange
            storedSession(draftSession.restoredWith(priceTiers = emptyList()))

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<SessionValidationException>(block = actionUnderTest)
        }

        @Test
        fun `a session without seat prices cannot be published`() {
            // Arrange
            storedSession(draftSession.restoredWith(seatPrices = emptyList()))

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<SessionValidationException>(block = actionUnderTest)
        }

        @Test
        fun `a session whose plan has seats without a price cannot be published`() {
            // Arrange
            whenever(plans.findSeats(planId)).thenReturn(listOf(seat, seat.copy(seatId = SeatId("seat-2"))))

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<SessionValidationException>(block = actionUnderTest)
        }

        @Test
        fun `a session whose plan has no seats cannot be published`() {
            // Arrange
            whenever(plans.findSeats(planId)).thenReturn(emptyList())

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<SessionValidationException>(block = actionUnderTest)
        }

        @Test
        fun `losing a race to a request with the same key reports it as in progress`() {
            // Arrange
            whenever(sessions.save(any())).thenThrow(ConcurrentModificationException("race"))
            // Not recorded before the save, recorded by the winner after it
            whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(null, provisioningSession)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<IdempotencyKeyInProgressException>(block = actionUnderTest)
        }

        @Test
        fun `losing a race to an unrelated update is a conflict`() {
            // Arrange
            whenever(sessions.save(any())).thenThrow(ConcurrentModificationException("race"))

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { publish() }

            // Assert
            assertFailsWith<ConcurrentModificationException>(block = actionUnderTest)
        }
    }

    // ---------------------------------------------------------------- background provisioning

    @Nested
    inner class Provisioning {
        private val sessions =
            mock<SessionPort>().also {
                whenever(it.findById(sessionId)).thenReturn(provisioningSession)
                whenever(it.save(any())).thenAnswer { call -> call.getArgument(0) }
            }
        private val plans = mock<SeatingPlanPort>().also { whenever(it.findSeats(planId)).thenReturn(listOf(seat)) }
        private val outbox = mock<ProvisioningOutboxPort>().also { whenever(it.markCompleted(any())).thenReturn(true) }
        private val inventory = mock<InventoryProvisioningPort>()
        private val transactions =
            mock<PlatformTransactionManager>().also {
                whenever(it.getTransaction(any<TransactionDefinition>())).thenReturn(SimpleTransactionStatus())
            }
        private val service =
            SessionProvisioningService(
                sessions,
                plans,
                outbox,
                inventory,
                transactions,
                CatalogueProperties(
                    CatalogueProperties.InventoryOrders("http://inventory"),
                    provisioningWorker = CatalogueProperties.ProvisioningWorker(maxAttempts = MAX_ATTEMPTS),
                ),
            )
        private val task = ProvisioningOutboxTask("outbox-1", sessionId, 1, REQUEST_ID, claimGeneration = 2)

        private fun inventoryFails(error: Exception) = doThrow(error).whenever(inventory).provisionSessionInventory(any(), any())

        private fun savedState(): SessionStatus {
            val saved = argumentCaptor<Session>()
            verify(sessions).save(saved.capture())
            return saved.firstValue.state
        }

        @Test
        fun `a due task sends the session to Inventory and marks it ready`() {
            // Arrange
            whenever(outbox.claimNextPending()).thenReturn(task, null)

            // Act
            service.processPendingTasks()

            // Assert
            verify(inventory).provisionSessionInventory(provisioningSession, listOf(seat))
            verify(outbox).markCompleted(task)
            assertEquals(SessionStatus.READY, savedState())
        }

        /** Correlation id in the MDC while Inventory & Orders is called, i.e. the one the client forwards. */
        private fun correlationIdSeenByInventory(task: ProvisioningOutboxTask): String? {
            var seen: String? = null
            doAnswer { seen = MDC.get("requestId") }.whenever(inventory).provisionSessionInventory(any(), any())
            service.processSingleTask(task)
            return seen
        }

        @Test
        fun `a task runs under the correlation id of the request that enqueued it`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = correlationIdSeenByInventory(task)

            // Assert
            assertEquals(REQUEST_ID, actualValue)
        }

        @Test
        fun `a task enqueued without a correlation id runs under its outbox id`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = correlationIdSeenByInventory(task.copy(correlationId = null))

            // Assert
            assertEquals("outbox-1", actualValue)
        }

        /** Log records of the service written while [action] runs. */
        private fun logsOf(action: () -> Unit): List<ILoggingEvent> {
            val records = ListAppender<ILoggingEvent>().apply { start() }
            val logger = LoggerFactory.getLogger(SessionProvisioningService::class.java) as Logger
            logger.addAppender(records)
            try {
                action()
            } finally {
                logger.detachAppender(records)
            }
            return records.list
        }

        @Test
        fun `a failed attempt is logged with its number`() {
            // Arrange
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.PENDING)

            // Act
            val failure = logsOf { service.processSingleTask(task) }.single { it.level == Level.WARN }

            // Assert
            assertEquals(
                "Provisioning attempt 2 failed for session 'session-1' (outbox 'outbox-1'): inventory unavailable",
                failure.formattedMessage,
            )
            assertEquals(REQUEST_ID, failure.mdcPropertyMap["requestId"])
        }

        @Test
        fun `a failure before the call to Inventory says so`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(null)
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.PENDING)

            val records = logsOf { service.processSingleTask(task) }

            // Act
            val failure = records.single { it.level == Level.WARN }

            // Assert
            assertTrue(failure.formattedMessage.contains("before calling Inventory & Orders"), failure.formattedMessage)
        }

        @Test
        fun `the correlation id of a task is cleared once it is processed`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            service.processSingleTask(task)

            // Assert
            assertNull(MDC.get("requestId"))
        }

        @Test
        fun `the correlation id of the scheduled run is restored once a task is over`() {
            // Arrange
            MDC.put("requestId", "provisioning-run")

            // Act
            try {
                service.processSingleTask(task)

                // Assert
                assertEquals("provisioning-run", MDC.get("requestId"))
            } finally {
                MDC.remove("requestId")
            }
        }

        @Test
        fun `the claim after a task runs again under the correlation id of the scheduled run`() {
            // Arrange
            val idsSeenByClaims = mutableListOf<String?>()
            whenever(outbox.claimNextPending()).thenAnswer {
                idsSeenByClaims.add(MDC.get("requestId"))
                if (idsSeenByClaims.size == 1) task else null
            }
            MDC.put("requestId", "provisioning-run")

            // Act
            try {
                service.processPendingTasks()
            } finally {
                MDC.remove("requestId")
            }

            // Assert: the first claim and the one after the task, which finds the outbox empty
            assertEquals(listOf<String?>("provisioning-run", "provisioning-run"), idsSeenByClaims)
        }

        @Test
        fun `a failed attempt below the limit is recorded and the session stays provisioning`() {
            // Arrange
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(task, "inventory unavailable", MAX_ATTEMPTS)).thenReturn(OutboxStatus.PENDING)

            // Act
            service.processSingleTask(task)

            // Assert
            verify(outbox).recordFailure(task, "inventory unavailable", MAX_ATTEMPTS)
            verify(sessions, never()).save(any())
        }

        @Test
        fun `a rejected provisioning request fails without retrying`() {
            // Arrange
            val rejection = ProvisioningRejectedException(409, IllegalStateException("Conflict"))
            val message = "Inventory & Orders rejected provisioning with HTTP 409"
            inventoryFails(rejection)
            whenever(outbox.recordFailure(task, message, 1))
                .thenReturn(OutboxStatus.FAILED)

            // Act
            service.processSingleTask(task)

            // Assert
            verify(outbox).recordFailure(task, message, 1)
            assertEquals(SessionStatus.FAILED, savedState())
        }

        @Test
        fun `the last failed attempt marks the session failed`() {
            // Arrange
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.FAILED)

            // Act
            service.processSingleTask(task)

            // Assert
            assertEquals(SessionStatus.FAILED, savedState())
        }

        @Test
        fun `a failure without a message is recorded with the name of the exception`() {
            // Arrange
            inventoryFails(IllegalStateException())

            // Act
            service.processSingleTask(task)

            // Assert
            verify(outbox).recordFailure(task, "IllegalStateException", MAX_ATTEMPTS)
        }

        @Test
        fun `a task whose session was deleted fails without writing a session`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(null)
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.FAILED)

            // Act
            service.processSingleTask(task)

            // Assert
            verify(sessions, never()).save(any())
        }

        @Test
        fun `a session deleted before ready is committed records the failure`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(provisioningSession, null, null)
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.PENDING)

            // Act
            service.processSingleTask(task)

            // Assert
            verify(outbox).recordFailure(task, "Session '${sessionId.value}' not found when marking READY", MAX_ATTEMPTS)
            verify(sessions, never()).save(any())
        }

        @Test
        fun `a successful attempt whose claim was taken over leaves the session and the task to the new owner`() {
            // Arrange: the lease expired during the call and another worker claimed the task again
            whenever(outbox.markCompleted(task)).thenReturn(false)

            // Act
            val warning = logsOf { service.processSingleTask(task) }.single { it.level == Level.WARN }

            // Assert
            verify(sessions, never()).save(any())
            verify(outbox, never()).recordFailure(any(), any(), any())
            assertEquals(
                "Claim 2 of outbox 'outbox-1' for session 'session-1' is no longer held: " +
                    "the outcome of this attempt is discarded",
                warning.formattedMessage,
            )
        }

        @Test
        fun `a failed attempt whose claim was taken over does not mark the session failed`() {
            // Arrange
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(task, "inventory unavailable", MAX_ATTEMPTS)).thenReturn(null)

            // Act
            val warnings = logsOf { service.processSingleTask(task) }.filter { it.level == Level.WARN }

            // Assert
            verify(sessions, never()).save(any())
            assertTrue(warnings.any { it.formattedMessage.contains("is no longer held") })
        }
    }

    // ---------------------------------------------------------------- queries

    @Nested
    inner class Queries {
        private val readySession = draftSession.restoredWith(state = SessionStatus.READY)
        private val sessions = mock<SessionPort>().also { whenever(it.findById(sessionId)).thenReturn(draftSession) }
        private val events =
            mock<EventPort>().also {
                whenever(it.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
            }
        private val service = SessionQueryService(sessions, events)
        private val key = SessionPageKey(readySession.startsAt, readySession.sessionId)

        @Test
        fun `a draft session is hidden from anonymous callers`() {
            // Arrange (inline inputs or shared fixtures)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.getVisibleSession(sessionId, null) }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `a draft session is visible to its owner but not public`() {
            // Arrange (inline inputs or shared fixtures)

            // Act
            val actualValue = service.getVisibleSession(sessionId, owner)

            // Assert
            assertEquals(VisibleSession(draftSession, isPublic = false), actualValue)
        }

        @Test
        fun `a ready session of a published event is public and visible to anyone`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(readySession)

            // Act
            val actualValue = service.getVisibleSession(sessionId, null)

            // Assert
            assertEquals(VisibleSession(readySession, isPublic = true), actualValue)
        }

        @Test
        fun `a ready session of an event that is not published is visible to its owner but not public`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(readySession)
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.ARCHIVED)

            // Act
            val actionUnderTest: () -> Unit = { service.getVisibleSession(sessionId, null) }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
            assertEquals(VisibleSession(readySession, isPublic = false), service.getVisibleSession(sessionId, owner))
        }

        @Test
        fun `the publication state of the event is read once per read`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(readySession)

            // Act
            service.getVisibleSession(sessionId, null)

            // Assert
            verify(events, times(1)).findPublicationState(eventId)
        }

        @Test
        fun `an unknown session is not found`() {
            // Arrange
            whenever(sessions.findById(sessionId)).thenReturn(null)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.getVisibleSession(sessionId, owner) }

            // Assert
            assertFailsWith<SessionNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `the sessions of an event that is not published are not listed`() {
            // Arrange
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.DRAFT)

            // Act (invoked by assertFailsWith)
            val actionUnderTest: () -> Unit = { service.listPublicSessions(eventId, key, 5) }

            // Assert
            assertFailsWith<EventNotFoundException>(block = actionUnderTest)
        }

        @Test
        fun `a page of public sessions keeps the key of its last row when more rows exist`() {
            // Arrange
            // The service reads one row more than the page to know whether another page exists
            whenever(sessions.findByEventAndStateAfter(eventId, SessionStatus.READY, key, 3)).thenReturn(
                listOf(
                    readySession,
                    readySession.restoredWith(sessionId = SessionId("session-2")),
                    readySession.restoredWith(sessionId = SessionId("session-3")),
                ),
            )

            // Act
            val page = service.listPublicSessions(eventId, key, 2)

            // Assert
            assertEquals(2, page.items.size)
            assertEquals(SessionPageKey(readySession.startsAt, SessionId("session-2")), page.nextKey)
        }
    }

    private companion object {
        const val MAX_ATTEMPTS = 2
        const val REQUEST_ID = "req-publication-1"
    }
}
