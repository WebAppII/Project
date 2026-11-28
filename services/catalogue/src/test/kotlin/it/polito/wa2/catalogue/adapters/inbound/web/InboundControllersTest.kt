package it.polito.wa2.catalogue.adapters.inbound.web

import it.polito.wa2.catalogue.adapters.inbound.web.common.UnsupportedApiVersionException
import it.polito.wa2.catalogue.adapters.inbound.web.events.EventController
import it.polito.wa2.catalogue.adapters.inbound.web.events.EventWriteRequestDto
import it.polito.wa2.catalogue.adapters.inbound.web.seatingplans.SeatDto
import it.polito.wa2.catalogue.adapters.inbound.web.seatingplans.SeatingPlanController
import it.polito.wa2.catalogue.adapters.inbound.web.seatingplans.SeatingPlanCreateRequestDto
import it.polito.wa2.catalogue.adapters.inbound.web.sessions.SessionController
import it.polito.wa2.catalogue.adapters.inbound.web.sessions.SessionWriteRequestDto
import it.polito.wa2.catalogue.adapters.inbound.web.sessions.MoneyRequestDto
import it.polito.wa2.catalogue.adapters.inbound.web.sessions.PriceTierRequestDto
import it.polito.wa2.catalogue.adapters.inbound.web.sessions.SeatPriceRequestDto
import it.polito.wa2.catalogue.adapters.inbound.web.venues.VenueController
import it.polito.wa2.catalogue.adapters.inbound.web.venues.VenueWriteRequestDto
import it.polito.wa2.catalogue.application.access.Caller
import it.polito.wa2.catalogue.application.events.EventCommandService
import it.polito.wa2.catalogue.application.idempotency.IdempotentResult
import it.polito.wa2.catalogue.application.seatingplans.SeatingPlanCommandService
import it.polito.wa2.catalogue.application.sessions.SessionCommandService
import it.polito.wa2.catalogue.application.sessions.SessionPublicationService
import it.polito.wa2.catalogue.application.sessions.SessionQueryService
import it.polito.wa2.catalogue.application.venues.VenueCommandService
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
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
import it.polito.wa2.catalogue.domain.sessions.VenueId
import it.polito.wa2.catalogue.domain.venues.Venue
import it.polito.wa2.catalogue.domain.venues.VenueDetails
import java.time.Instant
import java.time.OffsetDateTime
import java.security.Principal
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import org.mockito.kotlin.any
import org.mockito.kotlin.anyOrNull
import org.mockito.kotlin.eq
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import org.springframework.http.HttpStatus
import org.springframework.security.authentication.UsernamePasswordAuthenticationToken

class InboundControllersTest {
    private val organiserId = OrganiserId("organiser-1")
    private val caller = Caller(organiserId.value, false)
    private val principal: Principal =
        UsernamePasswordAuthenticationToken(organiserId.value, "n/a", emptyList())
    private val eventId = EventId("event-1")
    private val venueId = VenueId("venue-1")
    private val planId = PlanId("plan-1")
    private val seat = PlanSeat("seat-1", "Main", "A", "1")
    private val venue = Venue.create(venueId, organiserId, VenueDetails("Hall", "Turin", "Europe/Rome"))
    private val plan = SeatingPlan.create(planId, venueId, 1, "Main", listOf(seat))
    private val configuration = SessionConfiguration(
        venueId = venueId,
        planId = planId,
        startsAt = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
        endsAt = OffsetDateTime.parse("2027-07-10T23:00:00+02:00"),
        salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
        salesCloseAt = Instant.parse("2027-07-10T19:00:00Z"),
        priceTiers = listOf(PriceTier("tier-1", "Standard", Money.parseEur("12.00"))),
        seatPrices = listOf(SeatPrice(seat.seatId, "tier-1"))
    )
    private val eventDetails = EventDetails("Film", "Description", EventPublicationState.PUBLISHED)
    private val event = Event.create(eventId, organiserId, eventDetails)
    private val session = Session.createDraft(
        SessionId("session-1"),
        eventId,
        organiserId,
        configuration,
        venue,
        plan
    )

    @Test
    fun `event and venue creation map request and response and validate API version`() {
        val eventRequest = EventWriteRequestDto("Film", "Description", "PUBLISHED")
        assertEquals("Film", eventRequest.title)
        assertEquals("Description", eventRequest.description)
        assertEquals("PUBLISHED", eventRequest.publicationState)
        val eventService = mock<EventCommandService>()
        whenever(eventService.createEvent(eq(caller), eq("11111111-1111-4111-8111-111111111111"), eq(eventDetails)))
            .thenReturn(IdempotentResult(event, replayed = false))
        val eventResponse = EventController(eventService).createEvent(
            apiVersion = null,
            idempotencyKey = "11111111-1111-4111-8111-111111111111",
            body = eventRequest,
            principal = principal
        )
        assertEquals(HttpStatus.CREATED, eventResponse.statusCode)
        assertEquals("/events/event-1", eventResponse.headers.location?.path)
        assertEquals("\"1\"", eventResponse.headers.eTag)
        assertEquals("event-1", eventResponse.body?.eventId)
        assertEquals(organiserId.value, eventResponse.body?.organiserId)
        assertEquals("Film", eventResponse.body?.title)
        assertEquals("Description", eventResponse.body?.description)
        assertEquals("PUBLISHED", eventResponse.body?.publicationState)
        assertEquals(1L, eventResponse.body?.version)
        assertFailsWith<UnsupportedApiVersionException> {
            EventController(eventService).createEvent(
                "2.0",
                "11111111-1111-4111-8111-111111111111",
                EventWriteRequestDto("Film", "Description", "PUBLISHED"),
                principal
            )
        }

        val venueService = mock<VenueCommandService>()
        val venueRequest = VenueWriteRequestDto("Hall", "Turin", "Europe/Rome")
        assertEquals("Hall", venueRequest.name)
        assertEquals("Turin", venueRequest.address)
        assertEquals("Europe/Rome", venueRequest.timeZone)
        whenever(venueService.createVenue(eq(caller), eq("22222222-2222-4222-8222-222222222222"), eq(venue.details)))
            .thenReturn(IdempotentResult(venue, replayed = false))
        val venueResponse = VenueController(venueService).createVenue(
            null,
            "22222222-2222-4222-8222-222222222222",
            venueRequest,
            principal
        )
        assertEquals(HttpStatus.CREATED, venueResponse.statusCode)
        assertEquals("/venues/venue-1", venueResponse.headers.location?.path)
        assertEquals("venue-1", venueResponse.body?.venueId)
        assertEquals(organiserId.value, venueResponse.body?.organiserId)
        assertEquals("Hall", venueResponse.body?.name)
        assertEquals("Turin", venueResponse.body?.address)
        assertEquals("Europe/Rome", venueResponse.body?.timeZone)
        assertEquals(1L, venueResponse.body?.version)
    }

    @Test
    fun `seating plan creation maps seats and response headers`() {
        val service = mock<SeatingPlanCommandService>()
        whenever(
            service.createSeatingPlan(
                any(),
                any(),
                anyOrNull(),
                any(),
                any()
            )
        ).thenReturn(IdempotentResult(plan, replayed = false))

        val response = SeatingPlanController(service).createSeatingPlan(
            "venue-1",
            null,
            "33333333-3333-4333-8333-333333333333",
            SeatingPlanCreateRequestDto("Main", listOf(SeatDto("seat-1", "Main", "A", "1"))),
            principal
        )

        assertEquals(HttpStatus.CREATED, response.statusCode)
        assertEquals("/seating-plans/plan-1", response.headers.location?.path)
        assertEquals("plan-1", response.body?.planId)
        assertEquals("venue-1", response.body?.venueId)
        assertEquals(1L, response.body?.version)
        assertEquals("Main", response.body?.name)
        assertEquals(listOf(SeatDto("seat-1", "Main", "A", "1")), response.body?.seats)
    }

    @Test
    fun `session endpoints cover conditional reads creation and publication`() {
        val queryService = mock<SessionQueryService>()
        val commandService = mock<SessionCommandService>()
        val publicationService = mock<SessionPublicationService>()
        whenever(queryService.getVisibleSession(any(), anyOrNull())).thenReturn(session)
        whenever(queryService.isPublic(session)).thenReturn(true)

        val controller = SessionController(queryService, commandService, publicationService)
        val read = controller.getSessionById("session-1", null, null, principal)
        assertEquals(HttpStatus.OK, read.statusCode)
        assertEquals("\"1\"", read.headers.eTag)
        assertEquals(
            listOf(
                "session-1",
                "event-1",
                organiserId.value,
                "venue-1",
                "plan-1",
                "DRAFT",
                session.startsAt,
                session.endsAt,
                "Europe/Rome",
                "2027-07-10T21:00:00",
                session.salesOpenAt,
                session.salesCloseAt,
                listOf(
                    it.polito.wa2.catalogue.adapters.inbound.web.sessions.PriceTierResponseDto(
                        "tier-1",
                        "Standard",
                        it.polito.wa2.catalogue.adapters.inbound.web.sessions.MoneyResponseDto("12.00", "EUR")
                    )
                ),
                listOf(
                    it.polito.wa2.catalogue.adapters.inbound.web.sessions.SeatPriceResponseDto("seat-1", "tier-1")
                ),
                1L
            ),
            read.body?.let {
                listOf(
                    it.sessionId,
                    it.eventId,
                    it.organiserId,
                    it.venueId,
                    it.planId,
                    it.state,
                    it.startsAt,
                    it.endsAt,
                    it.timeZone,
                    it.startsLocal,
                    it.salesOpenAt,
                    it.salesCloseAt,
                    it.priceTiers,
                    it.seatPrices,
                    it.version
                )
            }
        )
        assertNotNull(read.headers.cacheControl)
        val notModified = controller.getSessionById("session-1", "1.0", "\"1\"", principal)
        assertEquals(HttpStatus.NOT_MODIFIED, notModified.statusCode)
        whenever(queryService.isPublic(session)).thenReturn(false)
        val privateRead = controller.getSessionById("session-1", null, null, principal)
        assertEquals("no-store", privateRead.headers.cacheControl)
        whenever(queryService.isPublic(session)).thenReturn(true)

        assertNull(
            SessionWriteRequestDto(
                "venue-1",
                "plan-1",
                "2027-07-10T21:00:00+02:00",
                salesOpenAt = "2026-01-01T10:00:00Z",
                salesCloseAt = "2027-07-10T19:00:00Z",
                priceTiers = listOf(PriceTierRequestDto("tier-1", "Standard", MoneyRequestDto("12.00", "EUR"))),
                seatPrices = listOf(SeatPriceRequestDto("seat-1", "tier-1"))
            ).toDomain().endsAt
        )
        val requestDto = SessionWriteRequestDto(
            "venue-1",
            "plan-1",
            "2027-07-10T21:00:00+02:00",
            "2027-07-10T23:00:00+02:00",
            "2026-01-01T10:00:00Z",
            "2027-07-10T19:00:00Z",
            listOf(PriceTierRequestDto("tier-1", "Standard", MoneyRequestDto("12.00", "EUR"))),
            listOf(SeatPriceRequestDto("seat-1", "tier-1"))
        )
        assertEquals(listOf("venue-1", "plan-1"), listOf(requestDto.venueId, requestDto.planId))
        assertEquals(
            listOf("2027-07-10T21:00:00+02:00", "2027-07-10T23:00:00+02:00"),
            listOf(requestDto.startsAt, requestDto.endsAt)
        )
        assertEquals(
            listOf("2026-01-01T10:00:00Z", "2027-07-10T19:00:00Z"),
            listOf(requestDto.salesOpenAt, requestDto.salesCloseAt)
        )
        val tierRequest = requestDto.priceTiers.single()
        assertEquals("tier-1", tierRequest.priceTierId)
        assertEquals("Standard", tierRequest.name)
        assertEquals("12.00", tierRequest.price.amount)
        assertEquals("EUR", tierRequest.price.currency)
        val seatRequest = requestDto.seatPrices.single()
        assertEquals("seat-1", seatRequest.seatId)
        assertEquals("tier-1", seatRequest.priceTierId)

        whenever(commandService.createSession(any(), any(), anyOrNull(), any()))
            .thenReturn(IdempotentResult(session, replayed = false))
        val created = controller.createSession(
            "event-1",
            null,
            "44444444-4444-4444-8444-444444444444",
            SessionWriteRequestDto(
                "venue-1",
                "plan-1",
                "2027-07-10T21:00:00+02:00",
                "2027-07-10T23:00:00+02:00",
                "2026-01-01T10:00:00Z",
                "2027-07-10T19:00:00Z",
                listOf(PriceTierRequestDto("tier-1", "Standard", MoneyRequestDto("12.00", "EUR"))),
                listOf(SeatPriceRequestDto("seat-1", "tier-1"))
            ),
            principal
        )
        assertEquals(HttpStatus.CREATED, created.statusCode)
        assertEquals("/sessions/session-1", created.headers.location?.path)
        assertEquals("DRAFT", created.body?.state)

        val provisioning = session.startProvisioning()
        whenever(
            publicationService.publishSession(
                any(),
                any(),
                anyOrNull(),
                any()
            )
        ).thenReturn(IdempotentResult(provisioning, replayed = false))
        val published = controller.publishSession(
            "session-1",
            null,
            "55555555-5555-4555-8555-555555555555",
            "\"1\"",
            principal
        )
        assertEquals(HttpStatus.ACCEPTED, published.statusCode)
        assertEquals("/sessions/session-1", published.headers.location?.path)
        assertEquals("PROVISIONING", published.body?.state)
    }
}
