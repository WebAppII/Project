package it.polito.wa2.catalogue.common.application

import it.polito.wa2.catalogue.common.domain.OrganiserId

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

    /**
     * Same as [ensureCanManage] for a resource that is public only in some states. When it is not
     * [publiclyVisible], a caller who may not manage it gets [notFound] (HTTP 404) instead of 403, like
     * the read of the same resource: the answer does not reveal that a private resource exists (L24, OWASP API1).
     * [publiclyVisible] is evaluated only for such a caller, so the owner never pays for the lookup it may need.
     */
    fun ensureCanManage(
        ownerId: OrganiserId,
        publiclyVisible: () -> Boolean,
        notFound: () -> RuntimeException,
        resource: () -> String
    ) {
        if (canManage(ownerId)) return
        if (!publiclyVisible()) throw notFound()
        ensureCanManage(ownerId, resource)
    }
}
