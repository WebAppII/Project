package it.polito.wa2.catalogue.common.adapters.persistence

import jakarta.persistence.PersistenceException
import org.hibernate.exception.ConstraintViolationException

/** SQLSTATE of a unique or primary key violation in PostgreSQL. */
private const val UNIQUE_VIOLATION = "23505"

/**
 * Whether this failure is the violation of the unique (or primary key) constraint named [constraint], and not
 * any other database error. Only that collision is a conflict the client can resolve by retrying (409): a
 * statement timeout, a lost connection or another constraint must keep surfacing as a server error (L11, L13).
 */
fun PersistenceException.isUniqueViolationOf(constraint: String): Boolean =
    generateSequence<Throwable>(this) { it.cause }
        .filterIsInstance<ConstraintViolationException>()
        .any { it.sqlState == UNIQUE_VIOLATION && it.constraintName.equals(constraint, ignoreCase = true) }
