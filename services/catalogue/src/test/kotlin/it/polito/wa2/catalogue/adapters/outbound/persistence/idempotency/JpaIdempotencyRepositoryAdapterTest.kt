package it.polito.wa2.catalogue.adapters.outbound.persistence.idempotency

import it.polito.wa2.catalogue.application.exceptions.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.application.exceptions.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.application.ports.outbound.IdempotencyScope
import it.polito.wa2.catalogue.domain.events.Event
import it.polito.wa2.catalogue.domain.events.EventDetails
import it.polito.wa2.catalogue.domain.events.EventPublicationState
import it.polito.wa2.catalogue.domain.sessions.EventId
import it.polito.wa2.catalogue.domain.sessions.OrganiserId
import jakarta.persistence.EntityManager
import jakarta.persistence.PersistenceException
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import java.util.Optional
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import org.mockito.kotlin.any
import org.mockito.kotlin.eq
import org.mockito.kotlin.mock
import org.mockito.kotlin.never
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever
import tools.jackson.databind.json.JsonMapper

class JpaIdempotencyRepositoryAdapterTest {
    private val now = Instant.parse("2026-06-01T00:00:00Z")
    private val scope = IdempotencyScope("organiser", "create-event", "key")
    private val recordId = IdempotencyRecordId("organiser", "create-event", "key")
    private val repository = mock<SpringDataIdempotencyRepository>()
    private val entityManager = mock<EntityManager>()
    private val adapter = JpaIdempotencyRepositoryAdapter(
        repository,
        entityManager,
        JsonMapper.builder().build(),
        Clock.fixed(now, ZoneOffset.UTC)
    )
    private val event = Event.create(
        EventId("event"),
        OrganiserId("organiser"),
        EventDetails("Film", "Description", EventPublicationState.PUBLISHED)
    )

    @Test
    fun `find result ignores absent and expired records and replays matching records`() {
        whenever(repository.findById(recordId)).thenReturn(Optional.empty())
        assertNull(adapter.findResult(scope, "hash", now, Event::class))

        whenever(repository.findById(recordId)).thenReturn(
            Optional.of(entity(createdAt = now.minusSeconds(1)))
        )
        assertNull(adapter.findResult(scope, "hash", now, Event::class))

        whenever(repository.findById(recordId)).thenReturn(
            Optional.of(
                entity(
                    requestHash = "hash",
                    responseBody = ResultSnapshots.toJson(JsonMapper.builder().build(), event),
                    createdAt = now
                )
            )
        )
        assertEquals(event, adapter.findResult(scope, "hash", now, Event::class))
    }

    @Test
    fun `find result rejects reused keys`() {
        whenever(repository.findById(recordId)).thenReturn(
            Optional.of(entity(requestHash = "different", createdAt = now))
        )
        assertFailsWith<IdempotencyKeyReusedException> {
            adapter.findResult(scope, "expected", now, Event::class)
        }
    }

    @Test
    fun `save result replaces expired records and persists the new snapshot`() {
        whenever(repository.findById(recordId)).thenReturn(
            Optional.of(entity(createdAt = now.minusSeconds(1)))
        )
        var savedRecord: IdempotencyRecordEntity? = null
        whenever(entityManager.persist(any<Any>())).thenAnswer {
            savedRecord = it.getArgument(0)
            null
        }

        adapter.saveResult(scope, "hash", event, now)

        verify(repository).delete(any<IdempotencyRecordEntity>())
        verify(repository).flush()
        assertEquals(recordId, savedRecord?.id)
        assertEquals("hash", savedRecord?.requestHash)
        assertEquals(now, savedRecord?.createdAt)
        assertEquals(event, ResultSnapshots.fromJson(
            JsonMapper.builder().build(),
            savedRecord!!.responseBody,
            Event::class
        ))
        verify(entityManager).flush()
    }

    @Test
    fun `save result maps persistence collisions to in progress and purge delegates`() {
        whenever(repository.findById(recordId)).thenReturn(
            Optional.of(entity(createdAt = now))
        )
        whenever(repository.deleteCreatedBefore(now)).thenReturn(2)
        org.mockito.kotlin.doThrow(PersistenceException("duplicate"))
            .whenever(entityManager).flush()

        assertFailsWith<IdempotencyKeyInProgressException> {
            adapter.saveResult(scope, "hash", event, now)
        }
        verify(repository, never()).delete(any<IdempotencyRecordEntity>())
        assertEquals(2, adapter.purgeExpired(now))
    }

    private fun entity(
        requestHash: String = "hash",
        responseBody: String = "{}",
        createdAt: Instant = now
    ) = IdempotencyRecordEntity(recordId, requestHash, responseBody, createdAt)
}
