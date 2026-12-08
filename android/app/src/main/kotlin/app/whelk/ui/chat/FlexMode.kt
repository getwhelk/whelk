package app.whelk.ui.chat

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import androidx.window.layout.WindowLayoutInfo

data class FoldBounds(
    val left: Int,
    val top: Int,
    val right: Int,
    val bottom: Int,
)

data class ChatBounds(
    val top: Int,
    val bottom: Int,
    val width: Int,
)

object FlexMode {
    fun composerHeight(
        chat: ChatBounds?,
        fold: FoldBounds?,
        minimumHalf: Int,
    ): Int? {
        if (chat == null || fold == null) return null
        val height = chat.bottom - chat.top
        if (chat.width <= 0 || height <= 0) return null
        if (fold.right - fold.left < chat.width * 0.8) return null
        if (fold.bottom - fold.top >= height / 4.0) return null
        val above = fold.top - chat.top
        val below = chat.bottom - fold.bottom
        if (above < minimumHalf || below < minimumHalf) return null
        return below
    }

    fun isTabletop(
        state: FoldingFeature.State,
        orientation: FoldingFeature.Orientation,
    ): Boolean = state == FoldingFeature.State.HALF_OPENED && orientation == FoldingFeature.Orientation.HORIZONTAL
}

@Composable
fun rememberTabletopFold(): FoldBounds? = rememberFold { FlexMode.isTabletop(it.state, it.orientation) }

@Composable
fun rememberBookFold(): FoldBounds? = rememberFold { it.orientation == FoldingFeature.Orientation.VERTICAL }

@Composable
private fun rememberFold(matches: (FoldingFeature) -> Boolean): FoldBounds? {
    val activity = LocalContext.current.findActivity() ?: return null
    val flow = remember(activity) { WindowInfoTracker.getOrCreate(activity).windowLayoutInfo(activity) }
    val layout: WindowLayoutInfo? by flow.collectAsStateWithLifecycle(initialValue = null)
    val feature =
        layout
            ?.displayFeatures
            ?.filterIsInstance<FoldingFeature>()
            ?.firstOrNull(matches) ?: return null
    return feature.bounds.let { FoldBounds(it.left, it.top, it.right, it.bottom) }
}

private tailrec fun Context.findActivity(): Activity? =
    when (this) {
        is Activity -> this
        is ContextWrapper -> baseContext.findActivity()
        else -> null
    }
