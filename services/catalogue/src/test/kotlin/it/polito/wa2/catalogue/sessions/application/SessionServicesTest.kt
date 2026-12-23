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
            assertEquals(SessionId("ses-created"), create().value.sessionId)
        }

        @Test
        fun `a session created by an administrator belongs to the organiser of the event`() {
            whenever(venues.findById(venueId)).thenReturn(foreignVenue)

            assertEquals(organiser, create(administrator).value.organiserId)
        }

        @Test
        fun `another organiser cannot create a session of a published event`() {
            assertFailsWith<ForbiddenOperationException> { create(stranger) }
        }

        @Test
        fun `to another organiser an event that is not published does not exist`() {
            val draftEvent = event.copy(details = event.details.copy(publicationState = EventPublicationState.DRAFT))
            whenever(events.findById(eventId)).thenReturn(draftEvent)

            assertFailsWith<EventNotFoundException> { create(stranger) }
        }

        @Test
        fun `an organiser cannot schedule a session in the venue of another organiser`() {
            whenever(venues.findById(venueId)).thenReturn(foreignVenue)

            assertFailsWith<ForbiddenOperationException> { create() }
        }

        @Test
        fun `a session of an unknown event is not found`() {
            assertFailsWith<EventNotFoundException> { create(event = EventId("missing")) }
        }

        @Test
        fun `a session in an unknown venue is invalid`() {
            whenever(venues.findById(venueId)).thenReturn(null)

            assertFailsWith<DomainValidationException> { create() }
        }

        @Test
        fun `a session with an unknown seating plan is invalid`() {
            whenever(plans.findById(planId)).thenReturn(null)

            assertFailsWith<DomainValidationException> { create() }
        }

        @Test
        fun `replacing a session with the same configuration keeps it`() {
            assertEquals(draftSession, service.replaceSession(owner, sessionId, 1, configuration))
        }

        @Test
        fun `replacing an unknown session is not found`() {
            assertFailsWith<SessionNotFoundException> {
                service.replaceSession(owner, SessionId("missing"), 1, configuration)
            }
        }

        @Test
        fun `to another organiser a draft session does not exist`() {
            // Checked before the version: a 412 would reveal the private session as well
            assertFailsWith<SessionNotFoundException> { service.replaceSession(stranger, sessionId, 99, configuration) }
            verify(sessions, never()).save(any())
        }

        @Test
        fun `another organiser cannot replace a public session`() {
            whenever(sessions.findById(sessionId)).thenReturn(draftSession.restoredWith(state = SessionStatus.READY))
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)

            assertFailsWith<ForbiddenOperationException> { service.replaceSession(stranger, sessionId, 1, configuration) }
        }

        @Test
        fun `the owner replaces a session without the event being looked up`() {
            service.replaceSession(owner, sessionId, 1, configuration)

            verify(events, never()).findPublicationState(any())
        }

        @Test
        fun `an administrator can replace the draft session of anyone`() {
            assertEquals(draftSession, service.replaceSession(administrator, sessionId, 1, configuration))
        }

        @Test
        fun `replacing a session from a stale version is refused`() {
            assertFailsWith<ConcurrentModificationException> { service.replaceSession(owner, sessionId, 2, configuration) }
        }

        @Test
        fun `a session that left the draft state cannot be replaced`() {
            whenever(sessions.findById(sessionId)).thenReturn(draftSession.restoredWith(state = SessionStatus.READY))

            assertFailsWith<SessionNotEditableException> { service.replaceSession(owner, sessionId, 1, configuration) }
        }

        @Test
        fun `replacing a session with an unknown seating plan is invalid`() {
            whenever(plans.findById(planId)).thenReturn(null)

            assertFailsWith<DomainValidationException> { service.replaceSession(owner, sessionId, 1, configuration) }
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
            val published = publish()

            assertEquals(SessionStatus.PROVISIONING, published.value.state)
            assertFalse(published.replayed)
            verify(outbox).enqueuePending(sessionId, REQUEST_ID)
        }

        @Test
        fun `a publication already recorded under the key is replayed without any check`() {
            whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(provisioningSession)

            val replay = publish(version = -1)

            assertTrue(replay.replayed)
            assertSame(provisioningSession, replay.value)
            verify(outbox, never()).enqueuePending(any(), anyOrNull())
        }

        @Test
        fun `publishing an unknown session is not found`() {
            assertFailsWith<SessionNotFoundException> { publish(session = SessionId("missing")) }
        }

        @Test
        fun `to another organiser a draft session does not exist`() {
            assertFailsWith<SessionNotFoundException> { publish(caller = stranger) }
            verify(outbox, never()).enqueuePending(any(), anyOrNull())
        }

        @Test
        fun `another organiser cannot publish a public session`() {
            storedSession(draftSession.restoredWith(state = SessionStatus.READY))

            assertFailsWith<ForbiddenOperationException> { publish(caller = stranger) }
        }

        @Test
        fun `publishing from a stale version is refused`() {
            assertFailsWith<ConcurrentModificationException> { publish(version = 2) }
        }

        @Test
        fun `a session whose event does not exist cannot be published`() {
            whenever(events.findPublicationState(eventId)).thenReturn(null)

            assertFailsWith<SessionValidationException> { publish() }
        }

        @Test
        fun `a session of an event still in draft cannot be published`() {
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.DRAFT)

            assertFailsWith<EventNotPublishedException> { publish() }
        }

        @Test
        fun `a session without price tiers cannot be published`() {
            storedSession(draftSession.restoredWith(priceTiers = emptyList()))

            assertFailsWith<SessionValidationException> { publish() }
        }

        @Test
        fun `a session without seat prices cannot be published`() {
            storedSession(draftSession.restoredWith(seatPrices = emptyList()))

            assertFailsWith<SessionValidationException> { publish() }
        }

        @Test
        fun `a session whose plan has seats without a price cannot be published`() {
            whenever(plans.findSeats(planId)).thenReturn(listOf(seat, seat.copy(seatId = SeatId("seat-2"))))

            assertFailsWith<SessionValidationException> { publish() }
        }

        @Test
        fun `a session whose plan has no seats cannot be published`() {
            whenever(plans.findSeats(planId)).thenReturn(emptyList())

            assertFailsWith<SessionValidationException> { publish() }
        }

        @Test
        fun `losing a race to a request with the same key reports it as in progress`() {
            whenever(sessions.save(any())).thenThrow(ConcurrentModificationException("race"))
            // Not recorded before the save, recorded by the winner after it
            whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(null, provisioningSession)

            assertFailsWith<IdempotencyKeyInProgressException> { publish() }
        }

        @Test
        fun `losing a race to an unrelated update is a conflict`() {
            whenever(sessions.save(any())).thenThrow(ConcurrentModificationException("race"))

            assertFailsWith<ConcurrentModificationException> { publish() }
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
        private val outbox = mock<ProvisioningOutboxPort>()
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
        private val task = ProvisioningOutboxTask("outbox-1", sessionId, 1, REQUEST_ID)

        private fun inventoryFails(error: Exception) = doThrow(error).whenever(inventory).provisionSessionInventory(any(), any())

        private fun savedState(): SessionStatus {
            val saved = argumentCaptor<Session>()
            verify(sessions).save(saved.capture())
            return saved.firstValue.state
        }

        @Test
        fun `a due task sends the session to Inventory and marks it ready`() {
            whenever(outbox.claimNextPending()).thenReturn(task, null)

            service.processPendingTasks()

            verify(inventory).provisionSessionInventory(provisioningSession, listOf(seat))
            verify(outbox).markCompleted(task.outboxId)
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
            assertEquals(REQUEST_ID, correlationIdSeenByInventory(task))
        }

        @Test
        fun `a task enqueued without a correlation id runs under its outbox id`() {
            assertEquals("outbox-1", correlationIdSeenByInventory(task.copy(correlationId = null)))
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
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.PENDING)

            val failure = logsOf { service.processSingleTask(task) }.single { it.level == Level.WARN }

            assertEquals(
                "Provisioning attempt 2 failed for session 'session-1' (outbox 'outbox-1'): inventory unavailable",
                failure.formattedMessage,
            )
            assertEquals(REQUEST_ID, failure.mdcPropertyMap["requestId"])
        }

        @Test
        fun `a failure before the call to Inventory says so`() {
            whenever(sessions.findById(sessionId)).thenReturn(null)
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.PENDING)

            val records = logsOf { service.processSingleTask(task) }

            val failure = records.single { it.level == Level.WARN }
            assertTrue(failure.formattedMessage.contains("before calling Inventory & Orders"), failure.formattedMessage)
        }

        @Test
        fun `the correlation id of a task is cleared once it is processed`() {
            service.processSingleTask(task)

            assertNull(MDC.get("requestId"))
        }

        @Test
        fun `a failed attempt below the limit is recorded and the session stays provisioning`() {
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(task.outboxId, "inventory unavailable", MAX_ATTEMPTS)).thenReturn(OutboxStatus.PENDING)

            service.processSingleTask(task)

            verify(outbox).recordFailure(task.outboxId, "inventory unavailable", MAX_ATTEMPTS)
            verify(sessions, never()).save(any())
        }

        @Test
        fun `a rejected provisioning request fails without retrying`() {
            val rejection = ProvisioningRejectedException(409, IllegalStateException("Conflict"))
            val message = "Inventory & Orders rejected provisioning with HTTP 409"
            inventoryFails(rejection)
            whenever(outbox.recordFailure(task.outboxId, message, 1))
                .thenReturn(OutboxStatus.FAILED)

            service.processSingleTask(task)

            verify(outbox).recordFailure(task.outboxId, message, 1)
            assertEquals(SessionStatus.FAILED, savedState())
        }

        @Test
        fun `the last failed attempt marks the session failed`() {
            inventoryFails(IllegalStateException("inventory unavailable"))
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.FAILED)

            service.processSingleTask(task)

            assertEquals(SessionStatus.FAILED, savedState())
        }

        @Test
        fun `a failure without a message is recorded with the name of the exception`() {
            inventoryFails(IllegalStateException())

            service.processSingleTask(task)

            verify(outbox).recordFailure(task.outboxId, "IllegalStateException", MAX_ATTEMPTS)
        }

        @Test
        fun `a task whose session was deleted fails without writing a session`() {
            whenever(sessions.findById(sessionId)).thenReturn(null)
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.FAILED)

            service.processSingleTask(task)

            verify(sessions, never()).save(any())
        }

        @Test
        fun `a session deleted before ready is committed records the failure`() {
            whenever(sessions.findById(sessionId)).thenReturn(provisioningSession, null, null)
            whenever(outbox.recordFailure(any(), any(), any())).thenReturn(OutboxStatus.PENDING)

            service.processSingleTask(task)

            verify(outbox).recordFailure(task.outboxId, "Session '${sessionId.value}' not found when marking READY", MAX_ATTEMPTS)
            verify(sessions, never()).save(any())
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
            assertFailsWith<SessionNotFoundException> { service.getVisibleSession(sessionId, null) }
        }

        @Test
        fun `a draft session is visible to its owner but not public`() {
            assertEquals(VisibleSession(draftSession, isPublic = false), service.getVisibleSession(sessionId, owner))
        }

        @Test
        fun `a ready session of a published event is public and visible to anyone`() {
            whenever(sessions.findById(sessionId)).thenReturn(readySession)

            assertEquals(VisibleSession(readySession, isPublic = true), service.getVisibleSession(sessionId, null))
        }

        @Test
        fun `a ready session of an event that is not published is visible to its owner but not public`() {
            whenever(sessions.findById(sessionId)).thenReturn(readySession)
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.ARCHIVED)

            assertFailsWith<SessionNotFoundException> { service.getVisibleSession(sessionId, null) }
            assertEquals(VisibleSession(readySession, isPublic = false), service.getVisibleSession(sessionId, owner))
        }

        @Test
        fun `the publication state of the event is read once per read`() {
            whenever(sessions.findById(sessionId)).thenReturn(readySession)

            service.getVisibleSession(sessionId, null)

            verify(events, times(1)).findPublicationState(eventId)
        }

        @Test
        fun `an unknown session is not found`() {
            whenever(sessions.findById(sessionId)).thenReturn(null)

            assertFailsWith<SessionNotFoundException> { service.getVisibleSession(sessionId, owner) }
        }

        @Test
        fun `the sessions of an event that is not published are not listed`() {
            whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.DRAFT)

            assertFailsWith<EventNotFoundException> { service.listPublicSessions(eventId, key, 5) }
        }

        @Test
        fun `a page of public sessions keeps the key of its last row when more rows exist`() {
            // The service reads one row more than the page to know whether another page exists
            whenever(sessions.findByEventAndStateAfter(eventId, SessionStatus.READY, key, 3)).thenReturn(
                listOf(
                    readySession,
                    readySession.restoredWith(sessionId = SessionId("session-2")),
                    readySession.restoredWith(sessionId = SessionId("session-3")),
                ),
            )

            val page = service.listPublicSessions(eventId, key, 2)

            assertEquals(2, page.items.size)
            assertEquals(SessionPageKey(readySession.startsAt, SessionId("session-2")), page.nextKey)
        }
    }

    private companion object {
        const val MAX_ATTEMPTS = 2
        const val REQUEST_ID = "req-publication-1"
    }
}
