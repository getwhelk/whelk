package app.whelk.core

import app.whelk.core.event.SessionEvent

internal fun List<SessionEvent>.untimed(): List<TimedSessionEvent> =
    map {
        TimedSessionEvent(timestampMs = null, event = it)
    }
