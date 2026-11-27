package it.polito.wa2.catalogue.adapters.inbound.web.common

import java.nio.charset.StandardCharsets
import java.util.Base64

/**
 * Envelope of every paginated collection (L11): the items, the opaque cursor of the next page (`null` on the
 * last one) and the limit actually applied, which may be lower than the requested one.
 */
data class PageResponseDto<T>(
    val items: List<T>,
    val nextCursor: String?,
    val limit: Int
)

/**
 * The `cursor` and `limit` query parameters of the collection contract.
 *
 * The cursor encodes the sort key of the last item of the previous page. It is opaque: base64url over a
 * text tagged with the collection kind and format version, so a cursor of one collection is rejected by
 * another and the encoding can change without breaking clients, which only echo it back.
 */
object Pagination {

    const val DEFAULT_LIMIT = 50
    const val MAX_LIMIT = 100

    private const val SEPARATOR = '|'
    private val encoder = Base64.getUrlEncoder().withoutPadding()
    private val decoder = Base64.getUrlDecoder()

    /**
     * Applies the `limit` contract: absent means [DEFAULT_LIMIT], above [MAX_LIMIT] is clamped,
     * not an integer is a 400 and below 1 is a 422.
     */
    fun limit(raw: String?): Int {
        if (raw == null) return DEFAULT_LIMIT
        val value = raw.trim().toIntOrNull()
            ?: raw.trim().toBigIntegerOrNull()?.let { if (it.signum() > 0) MAX_LIMIT else 0 }
            ?: throw InvalidRequestParameterException("limit", "'$raw' is not an integer")
        if (value < 1) throw InvalidRequestFieldException("limit", "must be at least 1")
        return value.coerceAtMost(MAX_LIMIT)
    }

    /** Encodes the sort key [parts] of a collection of [kind] into an opaque cursor. */
    fun encodeCursor(kind: String, vararg parts: String): String =
        encoder.encodeToString(listOf(kind, *parts).joinToString(SEPARATOR.toString()).toByteArray(StandardCharsets.UTF_8))

    /**
     * Decodes a cursor produced by [encodeCursor] for [kind] into its [arity] sort key parts and passes them to
     * [parse]. Returns `null` when no cursor was sent; a cursor that is not well formed, belongs to another
     * collection, or carries an invalid key is a 422.
     */
    fun <K> decodeCursor(raw: String?, kind: String, arity: Int, parse: (List<String>) -> K): K? {
        if (raw == null) return null
        val parts = try {
            String(decoder.decode(raw), StandardCharsets.UTF_8).split(SEPARATOR, limit = arity + 1)
        } catch (_: IllegalArgumentException) {
            throw invalidCursor()
        }
        if (parts.size != arity + 1 || parts[0] != kind || parts.drop(1).any { it.isEmpty() }) throw invalidCursor()
        return try {
            parse(parts.drop(1))
        } catch (_: RuntimeException) {
            throw invalidCursor()
        }
    }

    private fun invalidCursor() =
        InvalidRequestFieldException("cursor", "is not a nextCursor returned by this collection")
}
