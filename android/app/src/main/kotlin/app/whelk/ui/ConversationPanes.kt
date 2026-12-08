package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.viewModelScope
import androidx.window.core.layout.WindowSizeClass
import androidx.window.core.layout.computeWindowSizeClass
import app.whelk.R
import app.whelk.ui.chat.rememberBookFold
import app.whelk.ui.components.WhelkMark
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.whelk_core.PaneFold
import uniffi.whelk_core.PaneSide
import uniffi.whelk_core.SessionPanes
import uniffi.whelk_core.paneSplitAtFold
import uniffi.whelk_core.sessionPanesResize
import uniffi.whelk_core.sessionPanesShown
import kotlin.math.roundToInt

val CONVERSATION_SIDEBAR_WIDTH = 320.dp

fun isExpandedWidth(
    widthDp: Float,
    heightDp: Float,
): Boolean =
    WindowSizeClass.BREAKPOINTS_V1
        .computeWindowSizeClass(widthDp, heightDp)
        .isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_EXPANDED_LOWER_BOUND)

@Composable
fun AdaptiveWidth(content: @Composable (expanded: Boolean) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        content(isExpandedWidth(maxWidth.value, maxHeight.value))
    }
}

@Composable
fun ConversationPanes(
    expanded: Boolean,
    panes: SessionPanes,
    onPanes: (SessionPanes) -> Unit,
    list: @Composable (Modifier) -> Unit,
    detail: @Composable (String, PaneSide?) -> Unit,
    onFoldSplit: (Double?) -> Unit = {},
) {
    if (!expanded) {
        list(Modifier.testTag(TAG_LIST_PANE))
        return
    }
    Row(Modifier.fillMaxSize().background(WhelkTheme.colors.background)) {
        list(
            Modifier
                .width(CONVERSATION_SIDEBAR_WIDTH)
                .fillMaxHeight()
                .testTag(TAG_LIST_PANE),
        )
        Box(
            Modifier
                .width(WhelkSpacing.hairline)
                .fillMaxHeight()
                .background(WhelkTheme.colors.hairline),
        )
        val fold = rememberBookFold()
        val density = LocalDensity.current
        BoxWithConstraints(
            Modifier
                .weight(1f)
                .fillMaxHeight()
                .onGloballyPositioned { area ->
                    val bounds = area.boundsInWindow()
                    onFoldSplit(
                        fold?.let {
                            paneSplitAtFold(
                                bounds.width.toDouble(),
                                bounds.height.toDouble(),
                                PaneFold(
                                    (it.left - bounds.left).toDouble(),
                                    (it.top - bounds.top).toDouble(),
                                    (it.right - bounds.left).toDouble(),
                                    (it.bottom - bounds.top).toDouble(),
                                ),
                                with(density) { MINIMUM_PANE_WIDTH.toPx() }.toDouble(),
                            )
                        },
                    )
                }.testTag(TAG_DETAIL_PANE),
        ) {
            val shown = sessionPanesShown(panes, roomForTwo = true)
            when (shown.size) {
                0 -> NoConversationSelected()
                1 -> key(shown[0]) { detail(shown[0], null) }
                else -> TwoSessions(panes, onPanes, maxWidth, shown[0], shown[1], detail)
            }
        }
    }
}

@Composable
private fun TwoSessions(
    panes: SessionPanes,
    onPanes: (SessionPanes) -> Unit,
    width: Dp,
    primary: String,
    beside: String,
    detail: @Composable (String, PaneSide?) -> Unit,
) {
    val current by rememberUpdatedState(panes)
    val density = LocalDensity.current
    val widthPx = with(density) { width.toPx() }

    fun resize(split: Double) =
        onPanes(sessionPanesResize(current, split, width.value.toDouble(), MINIMUM_PANE_WIDTH.value.toDouble()))
    val drag = rememberDraggableState { delta -> if (widthPx > 0f) resize(current.split + delta / widthPx) }
    val dividerLabel = stringResource(R.string.pane_divider)
    val percent = (panes.split * 100).roundToInt()
    Row(Modifier.fillMaxSize()) {
        Box(Modifier.width(width * panes.split.toFloat()).fillMaxHeight()) {
            key(primary) { detail(primary, PaneSide.PRIMARY) }
        }
        Box(
            Modifier
                .zIndex(1f)
                .width(PANE_HANDLE_WIDTH)
                .fillMaxHeight()
                .draggable(drag, Orientation.Horizontal)
                .semantics {
                    contentDescription = dividerLabel
                    stateDescription = "$percent%"
                    progressBarRangeInfo = ProgressBarRangeInfo(panes.split.toFloat(), 0f..1f)
                    setProgress { target ->
                        resize(target.toDouble())
                        true
                    }
                }.testTag(TAG_PANE_DIVIDER),
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier
                    .width(WhelkSpacing.hairline)
                    .fillMaxHeight()
                    .background(WhelkTheme.colors.hairline),
            )
        }
        Box(Modifier.weight(1f).fillMaxHeight()) {
            key(beside) { detail(beside, PaneSide.BESIDE) }
        }
    }
}

val MINIMUM_PANE_WIDTH = 400.dp
private val PANE_HANDLE_WIDTH = 12.dp

const val TAG_PANE_DIVIDER = "pane-divider"

class PaneChrome(
    val side: PaneSide,
    val ownsAccent: Boolean,
    val focus: (Boolean) -> Unit,
    val close: () -> Unit,
)

const val TAG_SEND_ACCENT = "send-accent"
const val TAG_SEND_QUIET = "send-quiet"

fun paneCloseTag(side: PaneSide): String = "pane-close-${side.name.lowercase()}"

val SessionPanesSaver =
    listSaver<SessionPanes, Any?>(
        save = { listOf(it.primary, it.beside, it.previous, it.split) },
        restore = { SessionPanes(it[0] as String?, it[1] as String?, it[2] as String?, it[3] as Double) },
    )

const val TAG_LIST_PANE = "conversation-list-pane"
const val TAG_DETAIL_PANE = "conversation-detail-pane"

@Composable
private fun NoConversationSelected() {
    Column(
        Modifier
            .fillMaxSize()
            .statusBarsPadding()
            .padding(WhelkSpacing.gutter),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        WhelkMark(size = 72.dp, modifier = Modifier.padding(bottom = WhelkSpacing.large))
        Text(
            text = stringResource(R.string.conversation_none_selected),
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
            textAlign = TextAlign.Center,
        )
        Text(
            text = stringResource(R.string.conversation_none_selected_detail),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = WhelkSpacing.small),
        )
    }
}

class ConversationModels : ViewModel() {
    private val stores = mutableMapOf<String, ViewModelStore>()
    private val holds = mutableMapOf<String, Int>()
    private val handedOff = mutableSetOf<String>()
    private val running = mutableSetOf<String>()
    private val watchers = mutableMapOf<String, Job>()
    private var shown: Set<String> = emptySet()

    fun owner(conversationId: String): ViewModelStoreOwner {
        val store = stores.getOrPut(conversationId) { ViewModelStore() }
        return object : ViewModelStoreOwner {
            override val viewModelStore: ViewModelStore = store
        }
    }

    fun hold(conversationId: String) {
        holds[conversationId] = (holds[conversationId] ?: 0) + 1
        handedOff.remove(conversationId)
    }

    fun handOff(conversationId: String) {
        handedOff.add(conversationId)
    }

    fun release(conversationId: String) {
        holds[conversationId] = (holds[conversationId] ?: 1) - 1
        clearIfUnheld(conversationId)
    }

    fun show(conversationIds: Set<String>) {
        val previous = shown
        shown = conversationIds
        (previous - conversationIds).forEach(::clearIfUnheld)
    }

    fun watch(
        conversationId: String,
        turnRunning: StateFlow<Boolean>,
    ) {
        if (conversationId in watchers) return
        watchers[conversationId] =
            viewModelScope.launch {
                turnRunning.collect { runs ->
                    if (runs) {
                        running.add(conversationId)
                    } else {
                        running.remove(conversationId)
                        clearIfUnheld(conversationId)
                    }
                }
            }
    }

    private fun clearIfUnheld(conversationId: String) {
        if ((holds[conversationId] ?: 0) > 0 ||
            conversationId in shown ||
            conversationId in handedOff ||
            conversationId in running
        ) {
            return
        }
        holds.remove(conversationId)
        watchers.remove(conversationId)?.cancel()
        stores.remove(conversationId)?.clear()
    }

    override fun onCleared() {
        stores.values.forEach { it.clear() }
        stores.clear()
    }
}

class ConversationHold(
    private val models: ConversationModels,
    private val conversationId: String,
) : ViewModel() {
    init {
        models.hold(conversationId)
    }

    override fun onCleared() = models.release(conversationId)
}
