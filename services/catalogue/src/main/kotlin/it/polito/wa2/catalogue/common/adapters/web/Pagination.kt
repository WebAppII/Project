package it.polito.wa2.catalogue.common.adapters.web

import java.time.DateTimeException
import java.util.Base64

/**
 * Query parameters of the paginated collections (`cursor`, `limit`) and their opaque cursors (L11, L18).
 *
 * - `limit` defaults to [DEFAULT_LIMIT] and is clamped to [MAX_LIMIT]; a value below 1 is a 422.
 *   A value that is not an integer never reaches this object: Spring rejects it with a 400.
 * - A cursor is the base64url text of the sort key of the last item, prefixed by a format version, so the
 *   key layout can change without breaking the cursors already handed out. Clients must not parse it, and
 *   one this service did not issue is a 422.
 */
object Pagination {
    const val DEFAULT_LIMIT = 50
    const val MAX_LIMIT = 100

    private const val CURSOR_VERSION = "v1"
    private const val SEPARATOR = '|'
    private val encoder = Base64.getUrlEncoder().withoutPadding()
    private val decoder = Base64.getUrlDecoder()

    /** The page size to apply for the raw `limit` query parameter. */
    fun limit(raw: Long?): Int {
        val requested = raw ?: return DEFAULT_LIMIT
        if (requested < 1) throw InvalidQueryParameterException("limit", "must be at least 1")
        return minOf(requested, MAX_LIMIT.toLong()).toInt()
    }

    /** Opaque cursor for a sort key made of [parts]; only the last part may contain the separator. */
    fun encodeCursor(vararg parts: String): String {
        require(parts.dropLast(1).none { SEPARATOR in it }) { "only the last cursor part may contain '$SEPARATOR'" }
        val text = (listOf(CURSOR_VERSION) + parts).joinToString(SEPARATOR.toString())
        return encoder.encodeToString(text.toByteArray(Charsets.UTF_8))
    }

    /**
     * Decodes [raw] (`null` for the first page) into the [size] parts of a sort key, turned into a key by
     * [toKey]. A cursor that is not one of ours, or whose parts [toKey] rejects (an
     * [IllegalArgumentException] from a value object, or a [DateTimeException] from a timestamp), is a 422.
     */
    fun <K> decodeCursor(raw: String?, size: Int, toKey: (List<String>) -> K): K? {
        if (raw == null) return null
        val text =
            try {
                decoder.decode(raw).toString(Charsets.UTF_8)
            } catch (_: IllegalArgumentException) {
                throw invalidCursor()
            }
        val parts =
            text
                .split(SEPARATOR, limit = size + 1)
                .takeIf { it.size == size + 1 && it.first() == CURSOR_VERSION }
                ?.drop(1)
                ?: throw invalidCursor()
        return try {
            toKey(parts)
        } catch (_: IllegalArgumentException) {
            throw invalidCursor()
        } catch (_: DateTimeException) {
            throw invalidCursor()
        }
    }

    private fun invalidCursor() =
        InvalidQueryParameterException("cursor", "is not a cursor returned by this collection")
}
