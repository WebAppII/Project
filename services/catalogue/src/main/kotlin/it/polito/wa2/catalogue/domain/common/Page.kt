package it.polito.wa2.catalogue.domain.common

/**
 * One page of a keyset-paginated collection (L11, L18): [items] in the collection order and the sort key
 * of the last item when more items follow, or `null` on the last page. The web adapter turns [nextKey]
 * into an opaque cursor, so the key format never leaks into the contract.
 */
data class Page<T, K>(
    val items: List<T>,
    val nextKey: K?
) {
    companion object {
        /**
         * Builds a page from [rows] fetched with `LIMIT limit + 1`: the extra row only signals that a next page
         * exists, so it is dropped and the key of the last returned item becomes [nextKey].
         */
        fun <T, K> fromLookahead(rows: List<T>, limit: Int, keyOf: (T) -> K): Page<T, K> {
            val items = rows.take(limit)
            val nextKey = if (rows.size > limit) keyOf(items.last()) else null
            return Page(items, nextKey)
        }
    }
}
