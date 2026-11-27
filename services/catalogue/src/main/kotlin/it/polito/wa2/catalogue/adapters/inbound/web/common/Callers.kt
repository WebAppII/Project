package it.polito.wa2.catalogue.adapters.inbound.web.common

import it.polito.wa2.catalogue.application.access.Caller
import org.springframework.security.core.Authentication
import java.security.Principal

/** Realm role that grants administrator rights over every catalogue resource. */
const val ADMIN_ROLE = "ADMIN"

/** Authority produced for [ADMIN_ROLE] by the JWT converter, which prefixes realm roles with `ROLE_`. */
private const val ADMIN_AUTHORITY = "ROLE_$ADMIN_ROLE"

/**
 * Thrown when an operation that needs an identity is reached without an authenticated principal (HTTP 401).
 * The security filter chain normally rejects such requests first; this keeps the controllers safe anyway.
 */
class AuthenticationRequiredException : RuntimeException("Authentication is required for this operation")

/**
 * The [Caller] of an operation that requires authentication: the JWT subject and whether it holds the
 * administrator role. Throws [AuthenticationRequiredException] if there is no authenticated principal.
 */
fun callerOf(principal: Principal?): Caller =
    optionalCallerOf(principal) ?: throw AuthenticationRequiredException()

/** The [Caller] of a public operation, or `null` for an anonymous request. */
fun optionalCallerOf(principal: Principal?): Caller? {
    val authentication = principal as? Authentication ?: return null
    val subject = authentication.name?.takeIf { it.isNotBlank() } ?: return null
    val isAdmin = authentication.authorities.any { it.authority == ADMIN_AUTHORITY }
    return Caller(id = subject, isAdmin = isAdmin)
}
