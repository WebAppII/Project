package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.domain.ConcurrentModificationException
import org.springframework.http.HttpHeaders

/**
 * Helpers for version-based strong ETags (`"<version>"`) and the conditional headers built on them.
 * Both conditional headers carry a single ETag: `*` and lists of ETags are not supported.
 */
object HttpPreconditions {
    /** A strong ETag exactly as [etagOf] writes it: a quoted version without leading zeros. */
    private val VERSION_ETAG = Regex("\"(0|[1-9][0-9]*)\"")

    /** Strong ETag of a representation at [version]. */
    fun etagOf(version: Long): String = "\"$version\""

    /**
     * Extracts the requested version from [ifMatch] with the strong comparison `If-Match` requires
     * (L11). A missing or blank header results in 428. Only an ETag exactly as this
     * service emits it is accepted: `"4"` is version 4, while `W/"4"` (weak), `"04"` (another opaque tag),
     * `4` (not an ETag), `*` and lists result in 412.
     */
    fun expectedVersion(ifMatch: String?): Long {
        if (ifMatch.isNullOrBlank()) throw MissingPreconditionException(HttpHeaders.IF_MATCH)
        return VERSION_ETAG.matchEntire(ifMatch.trim())?.groupValues?.get(1)?.toLongOrNull()
            ?: throw ConcurrentModificationException("If-Match '$ifMatch' does not match the current ETag")
    }

    /**
     * Whether [header] (`If-None-Match`) matches [currentEtag], so the response can be a 304.
     * `If-None-Match` uses the weak comparison: `W/"3"` matches `"3"`. Any other value, `*` and lists
     * included, does not match, and the full representation is returned.
     */
    fun matchesIfNoneMatch(
        header: String?,
        currentEtag: String,
    ): Boolean {
        if (header.isNullOrBlank()) return false
        return header.trim().removePrefix("W/") == currentEtag
    }
}
