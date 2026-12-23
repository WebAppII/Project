package it.polito.wa2.catalogue.sessions.adapters.persistence

import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import it.polito.wa2.catalogue.common.domain.EventId
import it.polito.wa2.catalogue.sessions.application.ports.SessionPort
import it.polito.wa2.catalogue.sessions.domain.Session
import it.polito.wa2.catalogue.sessions.domain.SessionId
import it.polito.wa2.catalogue.sessions.domain.SessionNotFoundException
import it.polito.wa2.catalogue.sessions.domain.SessionPageKey
import it.polito.wa2.catalogue.sessions.domain.SessionStatus
import jakarta.persistence.EntityManager
import org.springframework.data.domain.Limit
import org.springframework.orm.ObjectOptimisticLockingFailureException
import org.springframework.stereotype.Repository
import java.time.Clock

/**
 * JPA-backed implementation of [SessionPort] for loading and saving [Session] aggregates.
 * Joins the transaction of the calling use case: it never opens its own (L19).
 *
 * Price tiers and seat prices are written explicitly rather than through cascades: replacing them is a
 * delete of the old rows (seat prices first, since they reference the tiers) followed by an insert of the
 * new ones, which avoids Hibernate ordering inserts before the deletes of rows with the same key.
 */
@Repository
class JpaSessionRepositoryAdapter(
    private val jpaRepository: SpringDataSessionRepository,
    private val priceTierRepository: SpringDataSessionPriceTierRepository,
    private val seatPriceRepository: SpringDataSessionSeatPriceRepository,
    private val entityManager: EntityManager,
    private val clock: Clock,
) : SessionPort {
    /**
     * Loads a [Session] by [sessionId], fetching price tiers and seat prices in two
     * separate queries to avoid a Cartesian product. Must run inside a transaction,
     * since both collections are populated in the same persistence context.
     */
    override fun findById(sessionId: SessionId): Session? {
        val sessionWithTiers =
            jpaRepository.findWithPriceTiersById(sessionId.value)
                ?: return null
        // Populate the second collection in the persistence context to avoid a Cartesian product
        jpaRepository.findWithSeatPricesById(sessionId.value)
        return sessionWithTiers.toDomain()
    }

    /**
     * Loads a keyset page of sessions. For a non-empty page, two additional
     * queries fetch price tiers and seat prices separately for all sessions (L18).
     * Must run inside a transaction, like [findById].
     */
    override fun findByEventAndStateAfter(
        eventId: EventId,
        state: SessionStatus,
        after: SessionPageKey?,
        limit: Int,
    ): List<Session> {
        val page =
            if (after == null) {
                jpaRepository.findFirstPageByEvent(eventId.value, state, Limit.of(limit))
            } else {
                jpaRepository.findPageByEventAfter(
                    eventId.value,
                    state,
                    after.startsAt,
                    after.sessionId.value,
                    Limit.of(limit),
                )
            }
        if (page.isEmpty()) return emptyList()
        val ids = page.map { it.sessionId }
        // Both queries populate the collections of the entities already in the persistence context
        jpaRepository.fetchPriceTiers(ids)
        jpaRepository.fetchSeatPrices(ids)
        return page.map { it.toDomain() }
    }

    override fun create(session: Session): Session {
        val now = clock.instant()
        // persist() forces an INSERT; merge() would first look for an existing row with the assigned id
        entityManager.persist(
            SessionEntity(
                sessionId = session.sessionId.value,
                eventId = session.eventId.value,
                organiserId = session.organiserId.value,
                venueId = session.venueId.value,
                planId = session.planId.value,
                state = session.state,
                startsAt = session.startsAt,
                endsAt = session.endsAt,
                timeZone = session.timeZone,
                startsLocal = session.startsLocal,
                salesOpenAt = session.salesOpenAt,
                salesCloseAt = session.salesCloseAt,
                configurationVersion = session.configurationVersion,
                version = session.version,
                createdAt = now,
                updatedAt = now,
            ),
        )
        insertPricing(session)
        return reload(session.sessionId)
    }

    /**
     * Saves changes to an existing session using optimistic locking (L19).
     * Throws [ConcurrentModificationException] if the stored version differs
     * or a concurrent update wins. Updating the session row advances its version.
     */
    override fun save(session: Session): Session {
        val entity =
            jpaRepository.findWithPriceTiersById(session.sessionId.value)
                ?: throw SessionNotFoundException(session.sessionId)
        jpaRepository.findWithSeatPricesById(session.sessionId.value)
        if (entity.version != session.version) {
            throw concurrentModification(session)
        }
        val current = entity.toDomain()
        // Seat price rows also store the plan id, so a new plan rewrites them even with the same seat ids
        val pricingChanged =
            current.priceTiers != session.priceTiers ||
                current.seatPrices != session.seatPrices ||
                current.planId != session.planId
        try {
            entity.venueId = session.venueId.value
            entity.planId = session.planId.value
            entity.state = session.state
            entity.startsAt = session.startsAt
            entity.endsAt = session.endsAt
            entity.timeZone = session.timeZone
            entity.startsLocal = session.startsLocal
            entity.salesOpenAt = session.salesOpenAt
            entity.salesCloseAt = session.salesCloseAt
            entity.configurationVersion = session.configurationVersion
            entity.updatedAt = clock.instant()
            jpaRepository.saveAndFlush(entity)
        } catch (_: ObjectOptimisticLockingFailureException) {
            throw concurrentModification(session)
        }
        if (pricingChanged) {
            seatPriceRepository.deleteAllBySessionId(session.sessionId.value)
            priceTierRepository.deleteAllBySessionId(session.sessionId.value)
            insertPricing(session)
        }
        return reload(session.sessionId)
    }

    private fun insertPricing(session: Session) {
        val sessionId = session.sessionId.value
        // Tiers first: seat prices reference them through a foreign key
        session.priceTiers.forEach { tier ->
            entityManager.persist(
                SessionPriceTierEntity(
                    sessionId = sessionId,
                    priceTierId = tier.priceTierId.value,
                    name = tier.name,
                    amount = tier.price.formattedAmount(),
                    currency = tier.price.currency.code,
                ),
            )
        }
        entityManager.flush()
        session.seatPrices.forEach { seatPrice ->
            entityManager.persist(
                SessionSeatPriceEntity(
                    sessionId = sessionId,
                    seatId = seatPrice.seatId.value,
                    planId = session.planId.value,
                    priceTierId = seatPrice.priceTierId.value,
                ),
            )
        }
        entityManager.flush()
    }

    /** Re-reads the session from the database, so the collections reflect the rows just written. */
    private fun reload(sessionId: SessionId): Session {
        entityManager.flush()
        entityManager.clear()
        return findById(sessionId) ?: throw SessionNotFoundException(sessionId)
    }

    private fun concurrentModification(session: Session) =
        ConcurrentModificationException("Session '${session.sessionId.value}' was modified concurrently")
}
