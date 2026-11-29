package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import org.springframework.http.HttpHeaders

/**
 * Helpers for version-based strong ETags (`"<version>"`) and the conditional headers built on them.
 */
object HttpPreconditions {
    /** Strong ETag of a representation at [version]. */
    fun etagOf(version: Long): String = "\"$version\""

    /**
     * Extracts the requested version from [ifMatch].
     * A missing or blank header results in 428. An unparseable version results in 412 (L11).
     */
    fun expectedVersion(ifMatch: String?): Long {
        if (ifMatch.isNullOrBlank()) throw MissingPreconditionException(HttpHeaders.IF_MATCH)
        return parseVersionEtag(ifMatch)
            ?: throw ConcurrentModificationException("If-Match '$ifMatch' does not match the current ETag")
    }

    /** Whether [header] (`If-None-Match`) matches [currentEtag], so the response can be a 304. */
    fun matchesIfNoneMatch(
        header: String?,
        currentEtag: String,
    ): Boolean {
        if (header.isNullOrBlank()) return false
        return header
            .split(",")
            .map { it.trim() }
            .any { candidate -> candidate == "*" || candidate.removePrefix("W/") == currentEtag }
    }

    /** Removes an optional W/ prefix and surrounding quotes, then parses the version as a Long. */
    private fun parseVersionEtag(etag: String): Long? =
        etag
            .trim()
            .removePrefix("W/")
            .removeSurrounding("\"")
            .toLongOrNull()
}
