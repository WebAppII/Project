package it.polito.wa2.catalogue.idempotency.application

import it.polito.wa2.catalogue.common.application.KEY
import it.polito.wa2.catalogue.common.application.commandRunner
import it.polito.wa2.catalogue.common.application.fixedClock
import it.polito.wa2.catalogue.common.application.inTransaction
import it.polito.wa2.catalogue.common.application.owner
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyPort
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.NullSource
import org.junit.jupiter.params.provider.ValueSource
import org.mockito.kotlin.any
import org.mockito.kotlin.eq
import org.mockito.kotlin.mock
import org.mockito.kotlin.verify
import org.mockito.kotlin.whenever
import java.time.Duration
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue

/**
 * Tests Idempotency-Key validation, request fingerprints, result replay, and retention (L11).
 */
class IdempotencyServicesTest {
    private val store = mock<IdempotencyPort>()
    private val runner = commandRunner(store)

    @Test
    fun `a key is trimmed and normalised to a UUID`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val scope = runner.scope("owner", "POST:/venues", " 00000000-0000-0000-0000-000000000022 ")

        // Assert
        assertEquals("00000000-0000-0000-0000-000000000022", scope.idempotencyKey)
    }

    @ParameterizedTest(name = "key \"{0}\"")
    @NullSource
    @ValueSource(strings = [" ", "not-a-uuid"])
    fun `a missing, blank or malformed key is rejected`(key: String?) {
        // Arrange (inline inputs or shared fixtures)

        // Act (invoked by assertFailsWith)
        val actionUnderTest: () -> Unit = { runner.scope("owner", "op", key) }

        // Assert
        assertFailsWith<MissingOrInvalidIdempotencyKeyException>(block = actionUnderTest)
    }

    @Test
    fun `equal request data has equal fingerprints and different data different ones`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = runner.fingerprint("a", 1)

        // Assert
        assertEquals(runner.fingerprint("a", 1), actualValue)
        assertNotEquals(runner.fingerprint("a", 1), runner.fingerprint("a", 2))
    }

    @Test
    fun `a command outside a transaction is refused`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actionUnderTest: () -> Unit = {
            runner.run(runner.scope("owner", "op", KEY), "hash", String::class) { "new" }
        }

        // Assert
        assertFailsWith<IllegalStateException>(block = actionUnderTest)
    }

    @Test
    fun `a recorded result is replayed without running the command again`() {
        // Arrange
        whenever(store.findResult(any(), any(), any(), eq(String::class))).thenReturn("previous")

        // Act
        val result =
            inTransaction {
                runner.run(runner.scope("owner", "op", KEY), "hash", String::class) { error("must not run") }
            }

        // Assert
        assertEquals("previous", result.value)
        assertTrue(result.replayed)
    }

    @Test
    fun `records are valid since the configured retention`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = twoHourRetention().validSince()

        // Assert
        assertEquals(Instant.parse("2026-05-31T22:00:00Z"), actualValue)
    }

    @Test
    fun `purging deletes the records older than the retention`() {
        // Arrange
        whenever(store.purgeExpired(any())).thenReturn(3)

        // Act
        twoHourRetention().purgeExpired()

        // Assert
        verify(store).purgeExpired(Instant.parse("2026-05-31T22:00:00Z"))
    }

    private fun twoHourRetention() =
        IdempotencyRetentionService(
            store,
            fixedClock,
            CatalogueProperties(
                CatalogueProperties.InventoryOrders("http://inventory"),
                idempotency = CatalogueProperties.Idempotency(retention = Duration.ofHours(2)),
            ),
        )
}
