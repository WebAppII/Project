package it.polito.wa2.catalogue.common.application

/**
 * Thrown when the authenticated caller is neither the owner of the resource nor an administrator,
 * or may not use a referenced resource (HTTP 403).
 */
class ForbiddenOperationException(
    override val message: String
) : RuntimeException(message)
