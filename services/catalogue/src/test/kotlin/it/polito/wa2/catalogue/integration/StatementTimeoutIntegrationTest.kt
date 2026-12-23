package it.polito.wa2.catalogue.integration

import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyPort
import java.sql.SQLException
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import org.springframework.beans.factory.annotation.Autowired
import org.springframework.dao.DataAccessException

/**
 * The SQL time budget on the real PostgreSQL (L13): every pooled connection carries `statement_timeout`, a
 * statement past it is cancelled by the database, and the purge raises the budget for its own transaction only.
 */
class StatementTimeoutIntegrationTest : PostgresIntegrationTest() {

    @Autowired
    private lateinit var idempotencyPort: IdempotencyPort

    @Test
    fun `every pooled connection carries the configured statement timeout`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = jdbc.queryForObject("show statement_timeout", String::class.java)

        // Assert
        assertEquals("1s", actualValue)
    }

    @Test
    fun `a statement past the budget is cancelled by the database`() {
        // Arrange
        val error = assertFailsWith<DataAccessException> { jdbc.queryForObject("select pg_sleep(1.5)", String::class.java) }

        // Act
        val sqlStates = generateSequence<Throwable>(error) { it.cause }.filterIsInstance<SQLException>().map { it.sqlState }

        // Assert
        assertTrue("57014" in sqlStates.toList(), "expected query_canceled (57014), got ${sqlStates.toList()}")
    }

    @Test
    fun `the purge budget lasts for its transaction only`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val insidePurge =
            inTx {
                idempotencyPort.purgeExpired(Instant.EPOCH)
                jdbc.queryForObject("show statement_timeout", String::class.java)
            }

        // Assert
        assertEquals("30s", insidePurge)
        // The connection went back to the pool with the default budget
        repeat(3) { assertEquals("1s", jdbc.queryForObject("show statement_timeout", String::class.java)) }
    }
}
