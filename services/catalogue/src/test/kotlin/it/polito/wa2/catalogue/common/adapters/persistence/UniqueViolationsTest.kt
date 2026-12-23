package it.polito.wa2.catalogue.common.adapters.persistence

import it.polito.wa2.catalogue.common.application.plan
import it.polito.wa2.catalogue.common.application.properties
import it.polito.wa2.catalogue.common.application.venue
import it.polito.wa2.catalogue.common.domain.ResourceConflictException
import it.polito.wa2.catalogue.idempotency.adapters.persistence.JpaIdempotencyRepositoryAdapter
import it.polito.wa2.catalogue.idempotency.adapters.persistence.SpringDataIdempotencyRepository
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyScope
import it.polito.wa2.catalogue.seatingplans.adapters.persistence.JpaSeatingPlanAdapter
import it.polito.wa2.catalogue.seatingplans.adapters.persistence.SpringDataPlanSeatRepository
import it.polito.wa2.catalogue.seatingplans.adapters.persistence.SpringDataSeatingPlanRepository
import jakarta.persistence.EntityManager
import jakarta.persistence.PersistenceException
import jakarta.persistence.QueryTimeoutException
import java.sql.SQLException
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertSame
import kotlin.test.assertTrue
import org.hibernate.exception.ConstraintViolationException
import org.mockito.kotlin.any
import org.mockito.kotlin.doThrow
import org.mockito.kotlin.mock
import org.mockito.kotlin.whenever
import tools.jackson.databind.json.JsonMapper

/**
 * Only the collision on the expected unique constraint is a 409 (L11, L13): any other database failure, such as a
 * statement timeout or another constraint, reaches the client as a server error instead of a misleading conflict.
 */
class UniqueViolationsTest {

    private fun violationOf(constraint: String, sqlState: String = "23505") =
        PersistenceException(
            "flush failed",
            ConstraintViolationException("violation", SQLException("violation", sqlState), "insert ...", constraint),
        )

    // ---------------------------------------------------------------- classification

    @Test
    fun `a unique violation of the named constraint is recognised, also wrapped and in another case`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = violationOf("uq_seating_plans_venue_version").isUniqueViolationOf("uq_seating_plans_venue_version")

        // Assert
        assertTrue(actualValue)
        assertTrue(violationOf("UQ_SEATING_PLANS_VENUE_VERSION").isUniqueViolationOf("uq_seating_plans_venue_version"))
    }

    @Test
    fun `another constraint, another SQLSTATE or a timeout is not that unique violation`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = violationOf("plan_seats_pkey").isUniqueViolationOf("uq_seating_plans_venue_version")

        // Assert
        assertFalse(actualValue)
        // 23503: foreign key violation
        assertFalse(violationOf("uq_seating_plans_venue_version", "23503").isUniqueViolationOf("uq_seating_plans_venue_version"))
        assertFalse(QueryTimeoutException("canceling statement due to statement timeout").isUniqueViolationOf("uq_seating_plans_venue_version"))
    }

    // ---------------------------------------------------------------- seating plans

    private val entityManager: EntityManager = mock()
    private val plans = JpaSeatingPlanAdapter(mock<SpringDataSeatingPlanRepository>(), mock<SpringDataPlanSeatRepository>(), entityManager)

    @Test
    fun `a plan colliding on the venue version is a conflict to retry`() {
        // Arrange
        whenever(entityManager.flush()).doThrow(violationOf("uq_seating_plans_venue_version"))

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { plans.create(plan) }

        // Assert
        assertFailsWith<ResourceConflictException>(block = actionUnderTest)
    }

    @Test
    fun `a plan whose insert times out is not reported as a conflict`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val timeout = QueryTimeoutException("canceling statement due to statement timeout")
        whenever(entityManager.flush()).doThrow(timeout)

        // Assert
        assertSame(timeout, assertFailsWith<QueryTimeoutException> { plans.create(plan) })
    }

    // ---------------------------------------------------------------- idempotency records

    private val records: SpringDataIdempotencyRepository = mock()
    private val idempotency =
        JpaIdempotencyRepositoryAdapter(
            records,
            entityManager,
            JsonMapper.builder().build(),
            Clock.fixed(Instant.parse("2026-01-01T00:00:00Z"), ZoneOffset.UTC),
            properties,
        )
    private val scope = IdempotencyScope("organiser", "POST /venues", "key-1")

    private fun saveVenue() = idempotency.saveResult(scope, "hash", venue, Instant.parse("2025-12-31T00:00:00Z"))

    @Test
    fun `a key stored first by a concurrent request is in progress`() {
        // Arrange
        whenever(records.findById(any())).thenReturn(Optional.empty())
        whenever(entityManager.flush()).doThrow(violationOf("idempotency_records_pkey"))

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { saveVenue() }

        // Assert
        assertFailsWith<IdempotencyKeyInProgressException>(block = actionUnderTest)
    }

    @Test
    fun `a record whose insert times out is not reported as a key in progress`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val timeout = QueryTimeoutException("canceling statement due to statement timeout")
        whenever(records.findById(any())).thenReturn(Optional.empty())
        whenever(entityManager.flush()).doThrow(timeout)

        // Assert
        assertSame(timeout, assertFailsWith<QueryTimeoutException> { saveVenue() })
    }
}
