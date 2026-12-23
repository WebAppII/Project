package it.polito.wa2.catalogue.idempotency.adapters.persistence

import it.polito.wa2.catalogue.common.adapters.persistence.isUniqueViolationOf
import it.polito.wa2.catalogue.config.CatalogueProperties
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyInProgressException
import it.polito.wa2.catalogue.idempotency.application.IdempotencyKeyReusedException
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyPort
import it.polito.wa2.catalogue.idempotency.application.ports.IdempotencyScope
import jakarta.persistence.EntityManager
import jakarta.persistence.PersistenceException
import java.time.Clock
import java.time.Instant
import kotlin.reflect.KClass
import org.springframework.stereotype.Repository
import tools.jackson.databind.ObjectMapper

/**
 * JPA-backed implementation of [IdempotencyPort] backed by `idempotency_records`.
 * Joins the transaction of the calling use case: it never opens its own (L19).
 */
@Repository
class JpaIdempotencyRepositoryAdapter(
    private val idempotencyRepository: SpringDataIdempotencyRepository,
    private val entityManager: EntityManager,
    private val objectMapper: ObjectMapper,
    private val clock: Clock,
    private val properties: CatalogueProperties
) : IdempotencyPort {

    override fun <T : Any> findResult(
        scope: IdempotencyScope,
        requestHash: String,
        notBefore: Instant,
        resultType: KClass<T>
    ): T? {
        val existing = idempotencyRepository.findById(scope.toRecordId()).orElse(null)
            ?.takeIf { !it.createdAt.isBefore(notBefore) }
            ?: return null
        if (existing.requestHash != requestHash) {
            throw IdempotencyKeyReusedException(scope.idempotencyKey)
        }
        return ResultSnapshots.fromJson(objectMapper, existing.responseBody, resultType)
    }

    override fun saveResult(scope: IdempotencyScope, requestHash: String, result: Any, notBefore: Instant) {
        val recordId = scope.toRecordId()
        // An expired record with the same key must make room for the new one
        idempotencyRepository.findById(recordId).orElse(null)
            ?.takeIf { it.createdAt.isBefore(notBefore) }
            ?.let {
                idempotencyRepository.delete(it)
                idempotencyRepository.flush()
            }
        // persist() forces an INSERT, so a duplicate key fails instead of being merged into an UPDATE
        try {
            entityManager.persist(
                IdempotencyRecordEntity(
                    id = recordId,
                    requestHash = requestHash,
                    responseBody = ResultSnapshots.toJson(objectMapper, result),
                    createdAt = clock.instant()
                )
            )
            entityManager.flush()
        } catch (ex: PersistenceException) {
            // Only a concurrent request that stored the same key first is "in progress"; any other failure
            // (a timeout, a lost connection) is not the client's to retry and stays a server error.
            if (!ex.isUniqueViolationOf(PRIMARY_KEY_CONSTRAINT)) throw ex
            throw IdempotencyKeyInProgressException(scope.idempotencyKey)
        }
    }

    /**
     * Deletes the expired records under the purge's own statement budget. `set_config(..., true)` is
     * `SET LOCAL`: it lasts until the end of the calling transaction, so the pooled connection returns with the
     * default budget of request work.
     */
    override fun purgeExpired(notBefore: Instant): Int {
        entityManager
            .createNativeQuery("select set_config('statement_timeout', :timeout, true)")
            .setParameter("timeout", "${properties.idempotency.purgeStatementTimeout.toMillis()}ms")
            .singleResult
        return idempotencyRepository.deleteCreatedBefore(notBefore)
    }

    private fun IdempotencyScope.toRecordId() =
        IdempotencyRecordId(callerId = callerId, endpoint = operation, idempotencyKey = idempotencyKey)

    private companion object {
        /** Primary key of `idempotency_records (caller_id, endpoint, idempotency_key)`, named by PostgreSQL. */
        const val PRIMARY_KEY_CONSTRAINT = "idempotency_records_pkey"
    }
}
