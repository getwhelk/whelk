package app.whelk.ui

import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView

class Haptics(
    private val view: View,
    private val enabled: () -> Boolean,
) {
    fun lightTap() {
        if (!enabled()) return
        view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
    }
}

@Composable
fun rememberHaptics(enabled: Boolean): Haptics {
    val view = LocalView.current
    val current = remember { arrayOf(enabled) }
    current[0] = enabled
    return remember(view) { Haptics(view) { current[0] } }
}
