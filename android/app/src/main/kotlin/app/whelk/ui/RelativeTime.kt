package app.whelk.ui

import android.icu.text.RelativeDateTimeFormatter
import android.text.format.DateUtils

fun relativeTime(
    epochMs: Long,
    now: Long = System.currentTimeMillis(),
): String =
    if (now - epochMs < DateUtils.MINUTE_IN_MILLIS) {
        RelativeDateTimeFormatter
            .getInstance()
            .format(RelativeDateTimeFormatter.Direction.PLAIN, RelativeDateTimeFormatter.AbsoluteUnit.NOW)
    } else {
        DateUtils.getRelativeTimeSpanString(epochMs, now, DateUtils.MINUTE_IN_MILLIS).toString()
    }
