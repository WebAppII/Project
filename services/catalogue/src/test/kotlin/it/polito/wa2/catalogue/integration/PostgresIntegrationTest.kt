package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.common.domain.SeatId
import it.polito.wa2.catalogue.sessions.domain.PriceTierId
import it.polito.wa2.catalogue.TestcontainersConfiguration
import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.VenueId
import it.polito.wa2.catalogue.events.application.ports.EventPort
import it.polito.wa2.catalogue.events.domain.Event
import it.polito.wa2.catalogue.events.domain.EventDetails
import it.polito.wa2.catalogue.events.domain.EventPublicationState
import it.polito.wa2.catalogue.seatingplans.application.ports.SeatingPlanPort
import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import it.polito.wa2.catalogue.sessions.application.ports.SessionPort
import it.polito.wa2.catalogue.sessions.domain.Money
import it.polito.wa2.catalogue.sessions.domain.PriceTier
import it.polito.wa2.catalogue.sessions.domain.SeatPrice
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionConfiguration
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.venues.application.ports.VenuePort
import it.polito.wa2.catalogue.venues.domain.Venue
import it.polito.wa2.catalogue.venues.domain.VenueDetails
import jakarta.persistence.EntityManagerFactory
import org.hibernate.SessionFactory
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.boot.test.context.SpringBootTest
import org.springframework.boot.webmvc.test.autoconfigure.AutoConfigureMockMvc
import org.springframework.context.annotation.Import
import org.springframework.jdbc.core.JdbcTemplate
import org.springframework.transaction.PlatformTransactionManager
import org.springframework.transaction.support.TransactionTemplate
import java.time.Duration
import java.time.Instant
import java.time.OffsetDateTime
import java.util.UUID
import java.util.concurrent.Callable
import java.util.concurrent.CountDownLatch
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlin.test.fail

/**
 * Base of the in-process integration tests on a real PostgreSQL.
 *
 * - All subclasses share one Spring application context and one PostgreSQL container
 *   through Spring's test context cache (L22).
 * - The schema is built by the Flyway chain and checked with `ddl-auto=validate` (L22 slide 46).
 * - Tests commit for real (no class-level `@Transactional`): commit-time constraints, row locks and the
 *   visibility between connections are exactly what these tests are about, and a rolled-back test
 *   cannot observe them (L22 slide 48). Isolation comes from unique identifiers per test.
 * - The background schedulers are pushed one hour away, so they do not claim outbox tasks or purge
 *   idempotency records while a test is looking at them.
 * - MockMvc is configured here rather than in a subclass, so HTTP-level tests reuse the same context
 *   and container instead of starting their own. Their bearer tokens come from [IntegrationTestTokens].
 */
@SpringBootTest(
    properties = [
        "catalogue.provisioning-worker.fixed-delay-ms=3600000",
        "catalogue.idempotency.purge-fixed-delay-ms=3600000",
        "spring.datasource.hikari.maximum-pool-size=20",
        "logging.level.org.hibernate.engine.internal.StatisticalLoggingSessionEventListener=WARN",
    ],
)
@AutoConfigureMockMvc
@Import(TestcontainersConfiguration::class, IntegrationTestTokens::class)
abstract class PostgresIntegrationTest {
    @Autowired
    protected lateinit var jdbc: JdbcTemplate

    @Autowired
    protected lateinit var venuePort: VenuePort

    @Autowired
    protected lateinit var seatingPlanPort: SeatingPlanPort

    @Autowired
    protected lateinit var eventPort: EventPort

    @Autowired
    protected lateinit var sessionPort: SessionPort

    @Autowired
    private lateinit var transactionManager: PlatformTransactionManager

    @Autowired
    private lateinit var entityManagerFactory: EntityManagerFactory

    protected val organiser = OrganiserId(uniqueId("org"))

    // ---------------------------------------------------------------- transactions

    /** Runs [block] in its own transaction, committed when it returns. */
    @Suppress("UNCHECKED_CAST")
    protected fun <T> inTx(block: () -> T): T = TransactionTemplate(transactionManager).execute { block() } as T

    // ---------------------------------------------------------------- test-data builders (L22 slide 50)

    protected fun uniqueId(prefix: String) = "${prefix}_${UUID.randomUUID()}"

    protected fun seats(vararg seatIds: String): List<PlanSeat> =
        seatIds.mapIndexed { index, seatId -> PlanSeat(SeatId(seatId), "Main", "A", "${index + 1}") }

    protected fun aVenue(): Venue =
        inTx {
            venuePort.create(
                Venue.create(VenueId(uniqueId("ven")), organiser, VenueDetails("Hall", "Turin", "Europe/Rome")),
            )
        }

    protected fun aPlan(
        venue: Venue,
        seats: List<PlanSeat> = seats("a1", "a2"),
    ): SeatingPlan =
        inTx {
            seatingPlanPort.create(
                SeatingPlan.create(
                    PlanId(uniqueId("plan")),
                    venue.venueId,
                    seatingPlanPort.nextVersion(venue.venueId),
                    "Main",
                    seats,
                ),
            )
        }

    protected fun anEvent(title: String = "Film"): Event =
        inTx {
            eventPort.create(
                Event(
                    EventId(uniqueId("evt")),
                    organiser,
                    EventDetails(title, "Description", EventPublicationState.PUBLISHED),
                    version = 1,
                ),
            )
        }

    protected fun standardPricing(plan: SeatingPlan) =
        Pair(
            listOf(PriceTier(PriceTierId("standard"), "Standard", Money.parseEur("12.00"))),
            plan.seats.map { SeatPrice(it.seatId, PriceTierId("standard")) },
        )

    protected fun aSession(
        event: Event,
        venue: Venue,
        plan: SeatingPlan,
        sessionId: SessionId = SessionId(uniqueId("ses")),
        startsAt: OffsetDateTime = OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
    ): Session {
        val (tiers, seatPrices) = standardPricing(plan)
        val configuration =
            SessionConfiguration(
                venueId = venue.venueId,
                planId = plan.planId,
                startsAt = startsAt,
                endsAt = null,
                salesOpenAt = Instant.parse("2026-01-01T10:00:00Z"),
                salesCloseAt = Instant.parse("2027-07-01T10:00:00Z"),
                priceTiers = tiers,
                seatPrices = seatPrices,
            )
        return inTx {
            sessionPort.create(Session.createDraft(sessionId, event.eventId, organiser, configuration, venue, plan))
        }
    }

    // ---------------------------------------------------------------- concurrency helpers (L22 Part 02)

    /**
     * Starts [parallelism] copies of [task] on separate threads behind a shared barrier
     * and returns the outcome of each one.
     */
    protected fun <T> runConcurrently(
        parallelism: Int,
        task: (Int) -> T,
    ): List<Result<T>> {
        val pool = Executors.newFixedThreadPool(parallelism)
        val start = CyclicBarrier(parallelism)
        try {
            return (0 until parallelism)
                .map { index ->
                    pool.submit(
                        Callable {
                            start.await(10, TimeUnit.SECONDS)
                            runCatching { task(index) }
                        },
                    )
                }.map { it.get(30, TimeUnit.SECONDS) }
        } finally {
            pool.shutdownNow()
        }
    }

    /**
     * Waits until some transaction of this database is blocked on a lock held by another one.
     * It is how a test knows that a second writer has reached the row (or index entry) the first one holds.
     */
    protected fun awaitTransactionBlockedOnLock(timeout: Duration = Duration.ofSeconds(10)) {
        val deadline = System.nanoTime() + timeout.toNanos()
        while (System.nanoTime() < deadline) {
            val waiting =
                jdbc.queryForObject(
                    "select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'",
                    Long::class.java,
                )
            if (waiting != null && waiting > 0) return
            Thread.sleep(10)
        }
        fail("No transaction was blocked on a lock within $timeout")
    }

    /**
     * Two writers start from the same version of an aggregate. [firstWrite] updates the row and keeps its
     * transaction open; [secondWrite] runs meanwhile, reads the committed (old) version, and blocks on the
     * row lock. When the first commits, the second must be refused with [ConcurrentModificationException]
     * instead of overwriting it (lost update, L19).
     */
    protected fun assertSecondWriterIsRefused(
        firstWrite: () -> Unit,
        secondWrite: () -> Unit,
    ) {
        val firstWritten = CountDownLatch(1)
        val releaseFirst = CountDownLatch(1)
        val pool = Executors.newFixedThreadPool(2)
        try {
            val first =
                pool.submit(
                    Callable {
                        inTx {
                            firstWrite()
                            firstWritten.countDown()
                            releaseFirst.await(10, TimeUnit.SECONDS)
                        }
                    },
                )
            assertTrue(firstWritten.await(10, TimeUnit.SECONDS), "The first writer did not write")
            val second = pool.submit(Callable { runCatching { inTx { secondWrite() } } })

            awaitTransactionBlockedOnLock()
            releaseFirst.countDown()

            first.get(10, TimeUnit.SECONDS)
            assertIs<ConcurrentModificationException>(second.get(10, TimeUnit.SECONDS).exceptionOrNull())
        } finally {
            releaseFirst.countDown()
            pool.shutdownNow()
        }
    }

    // ---------------------------------------------------------------- statement counting (L22 slide 55)

    /** Number of JDBC statements Hibernate prepared while running [block]. */
    protected fun statementsPreparedBy(block: () -> Unit): Long {
        val statistics = entityManagerFactory.unwrap(SessionFactory::class.java).statistics
        statistics.isStatisticsEnabled = true
        statistics.clear()
        block()
        return statistics.prepareStatementCount
    }
}
