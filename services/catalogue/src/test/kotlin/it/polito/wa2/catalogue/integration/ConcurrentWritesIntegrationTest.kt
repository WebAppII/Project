package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.common.domain.PlanId
import it.polito.wa2.catalogue.common.domain.ResourceConflictException
import it.polito.wa2.catalogue.seatingplans.domain.SeatingPlan
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs

/**
 * Two writers racing on the same row or index entry of PostgreSQL. The outcome depends on MVCC, row locks
 * and unique indexes, which a fake or a mocked repository cannot reproduce (L19, L22 slide 45).
 */
class ConcurrentWritesIntegrationTest : PostgresIntegrationTest() {

    @Test
    fun `a session saved concurrently from the same version keeps the first write and refuses the second`() {
        // Arrange
        val venue = aVenue()

        // Act
        val session = aSession(anEvent(), venue, aPlan(venue))

        // Assert
        assertSecondWriterIsRefused(
            firstWrite = { sessionPort.save(session.startProvisioning()) },
            secondWrite = { sessionPort.save(session.startProvisioning()) }
        )

        val row = jdbc.queryForMap("select state, version from sessions where session_id = ?", session.sessionId.value)
        assertEquals(mapOf("state" to "PROVISIONING", "version" to 2L), row)
    }

    @Test
    fun `an event saved concurrently from the same version keeps the first write and refuses the second`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val event = anEvent(title = "Original")

        // Assert
        assertSecondWriterIsRefused(
            firstWrite = { eventPort.save(event.copy(details = event.details.copy(title = "First"))) },
            secondWrite = { eventPort.save(event.copy(details = event.details.copy(title = "Second"))) }
        )

        val row = jdbc.queryForMap("select title, version from events where event_id = ?", event.eventId.value)
        assertEquals(mapOf("title" to "First", "version" to 2L), row)
    }

    @Test
    fun `a venue saved concurrently from the same version keeps the first write and refuses the second`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val venue = aVenue()

        // Assert
        assertSecondWriterIsRefused(
            firstWrite = { venuePort.save(venue.copy(details = venue.details.copy(name = "First"))) },
            secondWrite = { venuePort.save(venue.copy(details = venue.details.copy(name = "Second"))) }
        )

        val row = jdbc.queryForMap("select name, version from venues where venue_id = ?", venue.venueId.value)
        assertEquals(mapOf("name" to "First", "version" to 2L), row)
    }

    @Test
    fun `two plans created concurrently for one venue cannot take the same version`() {
        // Arrange
        val venue = aVenue()
        val bothReadTheNextVersion = CyclicBarrier(2)

        // Act
        val outcomes = runConcurrently(2) { index ->
            inTx {
                val version = seatingPlanPort.nextVersion(venue.venueId)
                bothReadTheNextVersion.await(10, TimeUnit.SECONDS)
                seatingPlanPort.create(
                    SeatingPlan.create(PlanId(uniqueId("plan")), venue.venueId, version, "Plan $index", seats("a1"))
                )
            }
        }

        // Assert
        assertEquals(listOf(1L), outcomes.mapNotNull { it.getOrNull() }.map { it.version })
        assertIs<ResourceConflictException>(outcomes.mapNotNull { it.exceptionOrNull() }.single())
        assertEquals(
            1L,
            jdbc.queryForObject("select count(*) from seating_plans where venue_id = ?", Long::class.java, venue.venueId.value)
        )
    }
}
