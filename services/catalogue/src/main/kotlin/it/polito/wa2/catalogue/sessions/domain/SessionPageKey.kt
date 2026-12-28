package it.polito.wa2.catalogue.sessions.domain

import java.time.Instant

/**
 * Keyset pagination key for an event's sessions (L18).
 * The session ID breaks ties between sessions with the same start time.
 */
data class SessionPageKey(
    val startsAt: Instant,
    val sessionId: SessionId,
)
