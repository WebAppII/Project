package it.polito.wa2.catalogue.application.access

import it.polito.wa2.catalogue.application.exceptions.ForbiddenOperationException
import it.polito.wa2.catalogue.domain.sessions.OrganiserId

/**
 * Authenticated identity on whose behalf a use case runs: its subject (the JWT `sub`) and whether it holds
 * the administrator role. Built by the web adapter, so the application layer never sees a security type.
 */
data class Caller(
    val id: String,
    val isAdmin: Boolean
) {
    init {
        require(id.isNotBlank()) { "caller id must not be blank" }
    }

    /** Whether the caller may manage a resource owned by [ownerId]: its owner, or an administrator. */
    fun canManage(ownerId: OrganiserId): Boolean = isAdmin || id == ownerId.value

    /**
     * Throws [ForbiddenOperationException] (HTTP 403) unless the caller may manage the resource described
     * by [resource], owned by [ownerId].
     */
    fun ensureCanManage(ownerId: OrganiserId, resource: () -> String) {
        if (!canManage(ownerId)) {
            throw ForbiddenOperationException("Only the owner or an administrator can manage ${resource()}")
        }
    }
}
