package it.polito.wa2.catalogue.application

import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.events.EventCommandService
import it.polito.wa2.catalogue.application.exceptions.ForbiddenOperationException
import it.polito.wa2.catalogue.application.exceptions.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.application.exceptions.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.application.exceptions.MissingOrInvalidIdempotencyKeyException
import it.polito.wa2.catalogue.application.idempotency.IdempotencyRetentionService
import it.polito.wa2.catalogue.application.idempotency.IdempotentCommandRunner
import it.polito.wa2.catalogue.application.ports.outbound.EventPort
import it.polito.wa2.catalogue.application.ports.outbound.IdGenerator
import it.polito.wa2.catalogue.application.ports.outbound.InventoryProvisioningPort
import it.polito.wa2.catalogue.application.ports.outbound.IdempotencyPort
import it.polito.wa2.catalogue.application.ports.outbound.OutboxStatus
import it.polito.wa2.catalogue.application.ports.outbound.ProvisioningOutboxPort
import it.polito.wa2.catalogue.application.ports.outbound.ProvisioningOutboxTask
import it.polito.wa2.catalogue.application.ports.outbound.SeatingPlanPort
import it.polito.wa2.catalogue.application.ports.outbound.SessionPort
import it.polito.wa2.catalogue.application.ports.outbound.VenuePort
import it.polito.wa2.catalogue.application.seatingplans.SeatingPlanCommandService
import it.polito.wa2.catalogue.application.sessions.SessionCommandService
import it.polito.wa2.catalogue.application.sessions.SessionPublicationService
import it.polito.wa2.catalogue.application.sessions.SessionProvisioningService
import it.polito.wa2.catalogue.application.sessions.SessionQueryService
import it.polito.wa2.catalogue.application.venues.VenueCommandService
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.domain.common.ConcurrentModificationException
import it.polito.wa2.catalogue.domain.common.DomainValidationException
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventNotFoundException
import it.polito.wa2.catalogue.domain.events.EventNotPublishedException
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.seatingplans.SeatingPlan
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.Money
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import it.polito.wa2.catalogue.domain.sessions.PlanId
import it.polito.wa2.catalogue.domain.sessions.PlanSeat
import it.polito.wa2.catalogue.domain.sessions.PriceTier
import it.polito.wa2.catalogue.domain.sessions.SeatPrice
import it.polito.wa2.catalogue.domain.sessions.Session
import it.polito.wa2.catalogue.domain.sessions.SessionConfiguration
import it.polito.wa2.catalogue.domain.sessions.SessionId
import it.polito.wa2.catalogue.domain.sessions.SessionNotEditableException
import it.polito.wa2.catalogue.domain.sessions.SessionNotFoundException
import it.polito.wa2.catalogue.domain.sessions.SessionPageKey
import it.polito.wa2.catalogue.domain.sessions.SessionStatus
import it.polito.wa2.catalogue.domain.sessions.SessionValidationException
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import it.polito.wa2.catalogue.domain.venues.VenueNotFoundException
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.test.assertFailsWith
import org.mockito.kotlin.any
import org.mockito.kotlin.eq
import org.mockito.kotlin.mock
import org.mockito.kotlin.never
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever
import org.springframework.transaction.support.TransactionSynchronizationManager
import org.springframework.transaction.PlatformTransactionManager
import org.springframework.transaction.TransactionDefinition
import org.springframework.transaction.support.SimpleTransactionStatus

class ApplicationServicesTest {
    private val organiser = OrganiserId("organiser-1")
    private val caller = Caller(organiser.value, false)
    private val venueId = VenueId("venue-1")
    private val planId = PlanId("plan-1")
    private val eventId = EventId("event-1")
    private val sessionId = SessionId("session-1")
    private val venue = Venue.create(venueId, organiser, VenueDetails("Hall", "Turin", "Europe/Rome"))
    private val seat = PlanSeat("seat-1", "Main", "A", "1")
    private val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))
    private val configuration = SessionConfiguration(
        venueId = venueId,
        planId = planId,
        startsAt = java.time.OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
        endsAt = java.time.OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
        salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
        salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
        priceTiers = listOf(PriceTier("tier-1", "Standard", Money.parseEur("12.00"))),
        seatPrices = listOf(SeatPrice(seat.seatId, "tier-1"))
    )
    private val eventDetails = EventDetails("Film", "Description", EventPublicationState.PUBLISHED)
    private val event = Event.create(eventId, organiser, eventDetails)
    private val session = Session.createDraft(sessionId, eventId, organiser, configuration, venue, plan)

    private fun commandRunner(port: IdempotencyPort = mock()): IdempotentCommandRunner {
        val properties = CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))
        val retention = IdempotencyRetentionService(
            port,
            Clock.fixed(Instant.parse("2026-06-01T00:00:00Z"), ZoneOffset.UTC),
            properties
        )
        return IdempotentCommandRunner(port, retention)
    }

    private fun <T> inTransaction(block: () -> T): T {
        TransactionSynchronizationManager.setActualTransactionActive(true)
        return try {
            block()
        } finally {
            TransactionSynchronizationManager.clear()
        }
    }

    @Test
    fun `caller authorizes owners and administrators only`() {
        val administrator = Caller("admin", true)
        assertTrue(caller.canManage(organiser))
        assertTrue(administrator.canManage(OrganiserId("someone-else")))
        assertFalse(Caller("other", false).canManage(organiser))
        assertFailsWith<ForbiddenOperationException> {
            Caller("other", false).ensureCanManage(organiser) { "event" }
        }
        assertFailsWith<IllegalArgumentException> { Caller(" ", false) }
    }

    @Test
    fun `event command creates and updates owned events and rejects invalid access or versions`() {
        val port = mock<EventPort>()
        val service = EventCommandService(port, IdGenerator { "$it-created" }, commandRunner())
        whenever(port.create(any())).thenAnswer { it.getArgument(0) }
        whenever(port.save(any())).thenAnswer { it.getArgument(0) }
        val created = inTransaction {
            service.createEvent(caller, "00000000-0000-0000-0000-000000000001", eventDetails)
        }
        assertEquals("evt-created", created.value.eventId.value)
        assertFalse(created.replayed)
        whenever(port.findById(eventId)).thenReturn(event)
        assertSame(event, service.replaceEvent(caller, eventId, 1, eventDetails))
        verify(port, never()).save(any())
        assertEquals(
            EventPublicationState.ARCHIVED,
            service.replaceEvent(
                caller, eventId, 1, eventDetails.copy(publicationState = EventPublicationState.ARCHIVED)
            ).details.publicationState
        )
        verify(port).save(any())
        assertFailsWith<EventNotFoundException> {
            service.replaceEvent(caller, EventId("missing"), 1, eventDetails)
        }
        assertFailsWith<ForbiddenOperationException> {
            service.replaceEvent(Caller("other", false), eventId, 1, eventDetails)
        }
        assertFailsWith<ConcurrentModificationException> {
            service.replaceEvent(caller, eventId, 2, eventDetails)
        }
    }

    @Test
    fun `venue commands create and replace while checking ownership and version`() {
        val port = mock<VenuePort>()
        val service = VenueCommandService(port, IdGenerator { "$it-created" }, commandRunner())
        whenever(port.create(any())).thenAnswer { it.getArgument(0) }
        whenever(port.save(any())).thenAnswer { it.getArgument(0) }
        val created = inTransaction { service.createVenue(caller, "00000000-0000-0000-0000-000000000002", venue.details) }
        assertEquals("ven-created", created.value.venueId.value)
        whenever(port.findById(venueId)).thenReturn(venue)
        assertSame(venue, service.replaceVenue(caller, venueId, 1, venue.details))
        val replacement = venue.details.copy(name = "New Hall")
        assertEquals("New Hall", service.replaceVenue(caller, venueId, 1, replacement).details.name)
        assertFailsWith<VenueNotFoundException> {
            service.replaceVenue(caller, VenueId("missing"), 1, replacement)
        }
        assertFailsWith<ForbiddenOperationException> {
            service.replaceVenue(Caller("other", false), venueId, 1, replacement)
        }
        assertFailsWith<ConcurrentModificationException> {
            service.replaceVenue(caller, venueId, 2, replacement)
        }
    }

    @Test
    fun `seating plan command validates venue and permissions before creating`() {
        val venuePort = mock<VenuePort>()
        val planPort = mock<SeatingPlanPort>()
        val service = SeatingPlanCommandService(
            venuePort, planPort, IdGenerator { "$it-created" }, commandRunner()
        )
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(planPort.nextVersion(venueId)).thenReturn(2)
        whenever(planPort.create(any())).thenAnswer { it.getArgument(0) }
        val created = inTransaction {
            service.createSeatingPlan(caller, venueId, "00000000-0000-0000-0000-000000000003", "Main", listOf(seat))
        }
        assertEquals("plan-created", created.value.planId.value)
        assertEquals(2, created.value.version)
        assertFailsWith<VenueNotFoundException> {
            inTransaction {
                service.createSeatingPlan(caller, VenueId("missing"), "00000000-0000-0000-0000-000000000004", "Main", listOf(seat))
            }
        }
        assertFailsWith<ForbiddenOperationException> {
            inTransaction {
                service.createSeatingPlan(
                    Caller("other", false), venueId, "00000000-0000-0000-0000-000000000005", "Main", listOf(seat)
                )
            }
        }
    }

    @Test
    fun `session commands validate references ownership and edit versions`() {
        val sessionPort = mock<SessionPort>()
        val eventPort = mock<EventPort>()
        val venuePort = mock<VenuePort>()
        val planPort = mock<SeatingPlanPort>()
        val service = SessionCommandService(
            sessionPort, eventPort, venuePort, planPort, IdGenerator { "$it-created" }, commandRunner()
        )
        whenever(eventPort.findById(eventId)).thenReturn(event)
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(planPort.findById(planId)).thenReturn(plan)
        whenever(sessionPort.create(any())).thenAnswer { it.getArgument(0) }
        whenever(venuePort.findById(venueId)).thenReturn(venue.copy(organiserId = OrganiserId("other")))
        val adminCreated = inTransaction {
            service.createSession(
                Caller("admin", true), eventId, "00000000-0000-0000-0000-000000000025", configuration
            )
        }
        assertEquals(organiser, adminCreated.value.organiserId)
        assertFailsWith<ForbiddenOperationException> {
            inTransaction {
                service.createSession(
                    Caller("other", false),
                    eventId,
                    "00000000-0000-0000-0000-000000000026",
                    configuration
                )
            }
        }
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        val created = inTransaction {
            service.createSession(caller, eventId, "00000000-0000-0000-0000-000000000006", configuration)
        }
        assertEquals("ses-created", created.value.sessionId.value)
        assertFailsWith<EventNotFoundException> {
            inTransaction {
                service.createSession(
                    caller, EventId("missing"), "00000000-0000-0000-0000-000000000007", configuration
                )
            }
        }
        whenever(sessionPort.findById(sessionId)).thenReturn(session)
        whenever(sessionPort.save(any())).thenAnswer { it.getArgument(0) }
        assertEquals(session, service.replaceSession(caller, sessionId, 1, configuration))
        assertFailsWith<SessionNotFoundException> {
            service.replaceSession(caller, SessionId("missing"), 1, configuration)
        }
        assertFailsWith<ForbiddenOperationException> {
            service.replaceSession(Caller("other", false), sessionId, 1, configuration)
        }
        assertFailsWith<ConcurrentModificationException> {
            service.replaceSession(caller, sessionId, 2, configuration)
        }
        whenever(sessionPort.findById(sessionId)).thenReturn(session.copy(state = SessionStatus.READY))
        assertFailsWith<SessionNotEditableException> { service.replaceSession(caller, sessionId, 1, configuration) }
    }

    @Test
    fun `session command reports missing references and blocks foreign venue use`() {
        val sessionPort = mock<SessionPort>()
        val eventPort = mock<EventPort>()
        val venuePort = mock<VenuePort>()
        val planPort = mock<SeatingPlanPort>()
        val service = SessionCommandService(
            sessionPort, eventPort, venuePort, planPort, IdGenerator { "$it-created" }, commandRunner()
        )
        whenever(eventPort.findById(eventId)).thenReturn(event)
        whenever(venuePort.findById(venueId)).thenReturn(null)
        assertFailsWith<DomainValidationException> {
            inTransaction {
                service.createSession(caller, eventId, "00000000-0000-0000-0000-000000000008", configuration)
            }
        }
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(planPort.findById(planId)).thenReturn(null)
        assertFailsWith<DomainValidationException> {
            inTransaction {
                service.createSession(caller, eventId, "00000000-0000-0000-0000-000000000009", configuration)
            }
        }
        whenever(planPort.findById(planId)).thenReturn(plan)
        val foreignVenue = venue.copy(organiserId = OrganiserId("other"))
        whenever(venuePort.findById(venueId)).thenReturn(foreignVenue)
        assertFailsWith<ForbiddenOperationException> {
            inTransaction {
                service.createSession(caller, eventId, "00000000-0000-0000-0000-000000000010", configuration)
            }
        }
        whenever(venuePort.findById(venueId)).thenReturn(venue)
        whenever(sessionPort.findById(sessionId)).thenReturn(session)
        whenever(planPort.findById(planId)).thenReturn(null)
        assertFailsWith<DomainValidationException> {
            service.replaceSession(caller, sessionId, 1, configuration)
        }
    }

    @Test
    fun `publication supports idempotent replay and validates state event and seat coverage`() {
        val sessions = mock<SessionPort>()
        val events = mock<EventPort>()
        val plans = mock<SeatingPlanPort>()
        val outbox = mock<ProvisioningOutboxPort>()
        val idempotency = mock<IdempotencyPort>()
        val retention = IdempotencyRetentionService(
            idempotency,
            Clock.fixed(Instant.parse("2026-06-01T00:00:00Z"), ZoneOffset.UTC),
            CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))
        )
        val service = SessionPublicationService(
            sessions, events, plans, outbox, idempotency, retention, commandRunner(idempotency)
        )
        whenever(sessions.findById(sessionId)).thenReturn(session)
        whenever(sessions.save(any())).thenAnswer { it.getArgument(0) }
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
        whenever(plans.findSeats(planId)).thenReturn(listOf(seat))
        val result = inTransaction {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000011", 1)
        }
        assertEquals(SessionStatus.PROVISIONING, result.value.state)
        assertFalse(result.replayed)

        assertFailsWith<SessionNotFoundException> {
            service.publishSession(caller, SessionId("missing"), "00000000-0000-0000-0000-000000000012", 1)
        }
        assertFailsWith<ForbiddenOperationException> {
            service.publishSession(
                Caller("other", false), sessionId, "00000000-0000-0000-0000-000000000013", 1
            )
        }
        assertFailsWith<ConcurrentModificationException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000014", 2)
        }

        val draftSession = session.copy(state = SessionStatus.DRAFT)
        whenever(sessions.findById(sessionId)).thenReturn(draftSession)
        whenever(events.findPublicationState(eventId)).thenReturn(null)
        assertFailsWith<SessionValidationException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000015", 1)
        }
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.DRAFT)
        assertFailsWith<EventNotPublishedException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000016", 1)
        }
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
        whenever(sessions.findById(sessionId)).thenReturn(session.copy(priceTiers = emptyList()))
        assertFailsWith<SessionValidationException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000026", 1)
        }
        whenever(sessions.findById(sessionId)).thenReturn(session.copy(seatPrices = emptyList()))
        assertFailsWith<SessionValidationException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000027", 1)
        }
        whenever(sessions.findById(sessionId)).thenReturn(draftSession)
        whenever(plans.findSeats(planId)).thenReturn(emptyList())
        assertFailsWith<SessionValidationException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000017", 1)
        }
        whenever(plans.findSeats(planId)).thenReturn(listOf(seat, seat.copy(seatId = "other")))
        assertFailsWith<SessionValidationException> {
            service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000018", 1)
        }

        val key = "00000000-0000-0000-0000-000000000019"
        whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(session)
        val replay = inTransaction { service.publishSession(caller, sessionId, key, -1) }
        assertTrue(replay.replayed)
        assertSame(session, replay.value)
    }

    @Test
    fun `publication distinguishes same-key races from unrelated concurrent updates`() {
        val sessions = mock<SessionPort>()
        val events = mock<EventPort>()
        val plans = mock<SeatingPlanPort>()
        val idempotency = mock<IdempotencyPort>()
        val retention = IdempotencyRetentionService(
            idempotency,
            Clock.fixed(Instant.parse("2026-06-01T00:00:00Z"), ZoneOffset.UTC),
            CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))
        )
        val service = SessionPublicationService(
            sessions, events, plans, mock(), idempotency, retention, commandRunner(idempotency)
        )
        whenever(sessions.findById(sessionId)).thenReturn(session)
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
        whenever(plans.findSeats(planId)).thenReturn(listOf(seat))
        whenever(sessions.save(any())).thenThrow(ConcurrentModificationException("race"))
        whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(null, session)
        assertFailsWith<IdempotencyKeyInProgressException> {
            inTransaction {
                service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000020", 1)
            }
        }

        whenever(idempotency.findResult(any(), any(), any(), eq(Session::class))).thenReturn(null)
        assertFailsWith<ConcurrentModificationException> {
            inTransaction {
                service.publishSession(caller, sessionId, "00000000-0000-0000-0000-000000000021", 1)
            }
        }
    }

    @Test
    fun `provisioning drains due tasks and marks successful sessions ready`() {
        val sessions = mock<SessionPort>()
        val plans = mock<SeatingPlanPort>()
        val outbox = mock<ProvisioningOutboxPort>()
        val provisioner = mock<InventoryProvisioningPort>()
        val transactionManager = mock<PlatformTransactionManager>()
        whenever(transactionManager.getTransaction(any<TransactionDefinition>()))
            .thenReturn(SimpleTransactionStatus())
        val service = SessionProvisioningService(
            sessions,
            plans,
            outbox,
            provisioner,
            transactionManager,
            CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))
        )
        val task = ProvisioningOutboxTask("outbox-1", sessionId, 1)
        whenever(outbox.claimNextPending()).thenReturn(task, null)
        whenever(sessions.findById(sessionId)).thenReturn(session, session.copy(state = SessionStatus.PROVISIONING))
        whenever(plans.findSeats(planId)).thenReturn(listOf(seat))
        whenever(sessions.save(any())).thenAnswer { it.getArgument(0) }
        service.processPendingTasks()
        verify(provisioner).provisionSessionInventory(session, listOf(seat))
        verify(outbox).markCompleted(task.outboxId)
        verify(sessions).save(any())
        assertEquals(null, org.slf4j.MDC.get("requestId"))
    }

    @Test
    fun `provisioning failures retry then mark a session failed`() {
        val sessions = mock<SessionPort>()
        val plans = mock<SeatingPlanPort>()
        val outbox = mock<ProvisioningOutboxPort>()
        val provisioner = mock<InventoryProvisioningPort>()
        val transactionManager = mock<PlatformTransactionManager>()
        whenever(transactionManager.getTransaction(any<TransactionDefinition>()))
            .thenReturn(SimpleTransactionStatus())
        val service = SessionProvisioningService(
            sessions,
            plans,
            outbox,
            provisioner,
            transactionManager,
            CatalogueProperties(
                CatalogueProperties.InventoryOrders("http://inventory"),
                provisioningWorker = CatalogueProperties.ProvisioningWorker(maxAttempts = 2)
            )
        )
        val task = ProvisioningOutboxTask("outbox-failed", sessionId, 2)
        whenever(sessions.findById(sessionId)).thenReturn(session.copy(state = SessionStatus.PROVISIONING))
        whenever(plans.findSeats(planId)).thenReturn(listOf(seat))
        whenever(outbox.recordFailure(task.outboxId, "inventory unavailable", 2)).thenReturn(OutboxStatus.FAILED)
        org.mockito.kotlin.doThrow(IllegalStateException("inventory unavailable"))
            .whenever(provisioner).provisionSessionInventory(any(), any())
        whenever(sessions.save(any())).thenAnswer { it.getArgument(0) }
        service.processSingleTask(task)
        verify(outbox).recordFailure(task.outboxId, "inventory unavailable", 2)
        verify(sessions).save(any())
        org.mockito.kotlin.doThrow(IllegalStateException())
            .whenever(provisioner).provisionSessionInventory(any(), any())
        val missingMessageTask = ProvisioningOutboxTask("outbox-no-message", sessionId, 2)
        service.processSingleTask(missingMessageTask)
        verify(outbox).recordFailure(missingMessageTask.outboxId, "IllegalStateException", 2)
        assertEquals(null, org.slf4j.MDC.get("requestId"))
    }

    @Test
    fun `provisioning records retryable failure and tolerates a deleted session`() {
        val sessions = mock<SessionPort>()
        val outbox = mock<ProvisioningOutboxPort>()
        val transactionManager = mock<PlatformTransactionManager>()
        whenever(transactionManager.getTransaction(any<TransactionDefinition>()))
            .thenReturn(SimpleTransactionStatus())
        val task = ProvisioningOutboxTask("outbox-retry", sessionId, 1)
        val service = SessionProvisioningService(
            sessions,
            mock(),
            outbox,
            mock(),
            transactionManager,
            CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))
        )
        whenever(sessions.findById(sessionId)).thenReturn(null)
        whenever(outbox.recordFailure(eq(task.outboxId), any(), any())).thenReturn(OutboxStatus.IN_PROGRESS)
        service.processSingleTask(task)
        verify(sessions, never()).save(any())

        whenever(outbox.recordFailure(eq(task.outboxId), any(), any())).thenReturn(OutboxStatus.FAILED)
        service.processSingleTask(task)
        verify(sessions, never()).save(any())
    }

    @Test
    fun `provisioning records failure if the session disappears before ready is committed`() {
        val sessions = mock<SessionPort>()
        val outbox = mock<ProvisioningOutboxPort>()
        val transactionManager = mock<PlatformTransactionManager>()
        whenever(transactionManager.getTransaction(any<TransactionDefinition>()))
            .thenReturn(SimpleTransactionStatus())
        val task = ProvisioningOutboxTask("outbox-disappeared", sessionId, 1)
        val service = SessionProvisioningService(
            sessions,
            mock(),
            outbox,
            mock(),
            transactionManager,
            CatalogueProperties(CatalogueProperties.InventoryOrders("http://inventory"))
        )
        whenever(sessions.findById(sessionId)).thenReturn(session, null, null)
        whenever(outbox.recordFailure(eq(task.outboxId), any(), any())).thenReturn(OutboxStatus.PENDING)
        service.processSingleTask(task)
        verify(outbox).recordFailure(
            task.outboxId,
            "Session '${sessionId.value}' not found when marking READY",
            5
        )
        verify(sessions, never()).save(any())
    }

    @Test
    fun `session queries conceal private records and page only published event sessions`() {
        val sessions = mock<SessionPort>()
        val events = mock<EventPort>()
        val service = SessionQueryService(sessions, events)
        whenever(sessions.findById(sessionId)).thenReturn(session)
        assertFailsWith<SessionNotFoundException> { service.getVisibleSession(sessionId, null) }
        assertSame(session, service.getVisibleSession(sessionId, caller))
        assertFalse(service.isPublic(session))
        val ready = session.copy(state = SessionStatus.READY)
        whenever(sessions.findById(sessionId)).thenReturn(ready)
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
        assertTrue(service.isPublic(ready))
        assertSame(ready, service.getVisibleSession(sessionId, null))
        whenever(sessions.findById(sessionId)).thenReturn(null)
        assertFailsWith<SessionNotFoundException> { service.getVisibleSession(sessionId, caller) }

        val key = SessionPageKey(ready.startsAt, ready.sessionId)
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.DRAFT)
        assertFailsWith<EventNotFoundException> { service.listPublicSessions(eventId, key, 5) }
        whenever(events.findPublicationState(eventId)).thenReturn(EventPublicationState.PUBLISHED)
        whenever(sessions.findByEventAndStateAfter(eventId, SessionStatus.READY, key, 3))
            .thenReturn(
                listOf(
                    ready,
                    ready.copy(sessionId = SessionId("session-2")),
                    ready.copy(sessionId = SessionId("session-3"))
                )
            )
        val page = service.listPublicSessions(eventId, key, 2)
        assertEquals(2, page.items.size)
        assertEquals(SessionPageKey(ready.startsAt, SessionId("session-2")), page.nextKey)
    }

    @Test
    fun `idempotency runner validates keys fingerprints and transaction boundaries`() {
        val port = mock<IdempotencyPort>()
        val runner = commandRunner(port)
        assertEquals(
            "00000000-0000-0000-0000-000000000022",
            runner.scope("owner", "POST:/venues", " 00000000-0000-0000-0000-000000000022 ").idempotencyKey
        )
        assertFailsWith<MissingOrInvalidIdempotencyKeyException> { runner.scope("owner", "op", null) }
        assertFailsWith<MissingOrInvalidIdempotencyKeyException> { runner.scope("owner", "op", " ") }
        assertFailsWith<MissingOrInvalidIdempotencyKeyException> { runner.scope("owner", "op", "not-a-uuid") }
        assertEquals(runner.fingerprint("a", 1), runner.fingerprint("a", 1))
        assertTrue(runner.fingerprint("a", 1) != runner.fingerprint("a", 2))
        assertFailsWith<IllegalStateException> {
            runner.run(
                runner.scope("owner", "op", "00000000-0000-0000-0000-000000000023"),
                "hash",
                String::class
            ) { "new" }
        }
        whenever(port.findResult(any(), any(), any(), eq(String::class))).thenReturn("previous")
        val result = inTransaction {
            runner.run(
                runner.scope("owner", "op", "00000000-0000-0000-0000-000000000024"),
                "hash",
                String::class
            ) { error("must not run") }
        }
        assertEquals("previous", result.value)
        assertTrue(result.replayed)
        assertTrue(IdempotencyKeyReusedException("key").message!!.contains("key"))
    }

    @Test
    fun `idempotency retention purges at the configured cutoff`() {
        val port = mock<IdempotencyPort>()
        val clock = Clock.fixed(Instant.parse("2026-06-01T00:00:00Z"), ZoneOffset.UTC)
        val retention = IdempotencyRetentionService(
            port,
            clock,
            CatalogueProperties(
                CatalogueProperties.InventoryOrders("http://inventory"),
                idempotency = CatalogueProperties.Idempotency(retention = java.time.Duration.ofHours(2))
            )
        )
        val cutoff = Instant.parse("2026-05-31T22:00:00Z")
        assertEquals(cutoff, retention.validSince())
        whenever(port.purgeExpired(cutoff)).thenReturn(3, 0)
        retention.purgeExpired()
        retention.purgeExpired()
        verify(port, org.mockito.kotlin.times(2)).purgeExpired(cutoff)
    }
}
