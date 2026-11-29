package it.polito.wa2.catalogue.sessions.application.ports

import it.polito.wa2.catalogue.seatingplans.domain.PlanSeat
import it.polito.wa2.catalogue.sessions.domain.Session

/**
 * Outbound port towards Inventory & Orders, used to prepare the seat inventory of a published session.
 */
interface InventoryProvisioningPort {
    /**
     * Sends the frozen [session] configuration, together with the [seats] of its seating plan,
     * to Inventory & Orders. Must be idempotent: retries with the same configuration succeed.
     * Throws on any non-successful outcome.
     */
    fun provisionSessionInventory(
        session: Session,
        seats: List<PlanSeat>,
    )
}

/** Signals a provisioning request rejected by Inventory & Orders (L13). */
class ProvisioningRejectedException(
    statusCode: Int,
    cause: Throwable,
) : RuntimeException("Inventory & Orders rejected provisioning with HTTP $statusCode", cause)
