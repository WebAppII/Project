package it.polito.wa2.catalogue.sessions.domain

import java.time.Instant

/**
 * Sort key of the session list of an event, `(startsAt, sessionId)`: the session id breaks ties between
 * sessions starting at the same instant, so the order is total and no session is skipped or repeated.
 */
data class SessionPageKey(
    val startsAt: Instant,
    val sessionId: SessionId
)
