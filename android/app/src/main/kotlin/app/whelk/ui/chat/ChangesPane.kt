package app.whelk.ui.chat

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.WhelkJson
import app.whelk.ui.AdaptiveWidth
import app.whelk.ui.CONVERSATION_SIDEBAR_WIDTH
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import uniffi.whelk_core.ChangeRow
import uniffi.whelk_core.ChangeSet
import uniffi.whelk_core.GitRef
import uniffi.whelk_core.StageState
import uniffi.whelk_core.changeRows
import uniffi.whelk_core.decodeChangeSet
import uniffi.whelk_core.decodeRefs
import uniffi.whelk_core.filterRefs
import uniffi.whelk_core.splitHunks

data class ChangesUi(
    val set: ChangeSet? = null,
    val rows: List<ChangeRow> = emptyList(),
    val loadFailed: Boolean = false,
    val selected: String? = null,
    val diff: String? = null,
    val message: String = "",
    val status: String? = null,
    val failed: Boolean = false,
    val busy: Boolean = false,
    val refs: List<GitRef> = emptyList(),
    val refSearch: String = "",
    val newRefName: String = "",
) {
    val shownRefs: List<GitRef> get() = filterRefs(refs, refSearch)
}

class ChangesController(
    private val scope: CoroutineScope,
    private val context: Context,
    private val target: () -> Pair<WhelkHubAdapter, String>?,
) {
    private val _ui = MutableStateFlow(ChangesUi())
    val ui: StateFlow<ChangesUi> = _ui.asStateFlow()

    fun load() {
        val (hub, session) = target() ?: return _ui.update { ChangesUi(loadFailed = true) }
        _ui.value = ChangesUi()
        scope.launch {
            runCatching { hub.changes(session) }
                .onSuccess(::take)
                .onFailure { _ui.update { it.copy(loadFailed = true) } }
        }
        loadRefs()
    }

    fun loadRefs() {
        val (hub, session) = target() ?: return
        scope.launch {
            runCatching { hub.changeRefs(session) }.onSuccess { body ->
                _ui.update { it.copy(refs = decodeRefs(body) ?: emptyList()) }
            }
        }
    }

    fun setRefSearch(value: String) = _ui.update { it.copy(refSearch = value) }

    fun setNewRefName(value: String) = _ui.update { it.copy(newRefName = value) }

    fun switchRef(name: String) = write("switch-ref", mapOf("ref" to name))

    fun createRef(worktree: Boolean) {
        val name = _ui.value.newRefName.trim()
        if (name.isEmpty()) return
        write("create-ref", mapOf("name" to name, "worktree" to worktree.toString()))
    }

    fun select(row: ChangeRow) {
        _ui.update { it.copy(selected = row.path, diff = null) }
        if (row.folder) return
        val (hub, session) = target() ?: return
        scope.launch {
            runCatching { hub.changeDiff(session, row.path) }.onSuccess { diff ->
                _ui.update { if (it.selected == row.path) it.copy(diff = diff) else it }
            }
        }
    }

    fun setMessage(message: String) = _ui.update { it.copy(message = message) }

    fun toggle(row: ChangeRow) =
        write(if (row.stage == StageState.STAGED) "unstage" else "stage", mapOf("path" to row.path))

    fun commit() = write("commit", mapOf("message" to _ui.value.message.trim()))

    fun initialize() = write("init", emptyMap())

    fun openPullRequest() = write("pr", emptyMap())

    fun update() = write("update", emptyMap())

    fun acceptHunk(index: UInt) = hunkWrite("accept-hunk", index)

    fun rejectHunk(index: UInt) = hunkWrite("reject-hunk", index)

    private fun hunkWrite(
        action: String,
        index: UInt,
    ) {
        val path = _ui.value.selected ?: return
        write(action, mapOf("path" to path, "hunk" to index.toString()))
    }

    private fun write(
        action: String,
        body: Map<String, String>,
    ) {
        val (hub, session) = target() ?: return
        _ui.update { it.copy(busy = true, status = null) }
        scope.launch {
            runCatching { hub.writeChanges(session, action, body) }
                .onSuccess { answer ->
                    if (action == "pr") {
                        val opened =
                            WhelkJson
                                .parseToJsonElement(answer)
                                .jsonObject["pr"]
                                ?.jsonPrimitive
                                ?.content
                        _ui.update { it.copy(status = opened, failed = false) }
                    } else if (action == "update") {
                        val said =
                            WhelkJson
                                .parseToJsonElement(answer)
                                .jsonObject["said"]
                                ?.jsonPrimitive
                                ?.content
                        _ui.update { it.copy(status = said, failed = false) }
                    } else {
                        take(answer)
                        if (action == "commit") _ui.update { it.copy(message = "") }
                        if (action == "create-ref") _ui.update { it.copy(newRefName = "") }
                        if (action == "switch-ref" || action == "create-ref") loadRefs()
                    }
                    _ui.value.rows
                        .firstOrNull { it.path == _ui.value.selected }
                        ?.let(::select)
                }.onFailure { failure ->
                    val said = (failure as? AdapterException)?.error?.userMessage(context) ?: failure.message
                    _ui.update { it.copy(status = said, failed = true) }
                }
            _ui.update { it.copy(busy = false) }
        }
    }

    private fun take(body: String) {
        val set = decodeChangeSet(body) ?: return _ui.update { it.copy(loadFailed = true) }
        _ui.update { it.copy(set = set, rows = changeRows(set.files), loadFailed = false, failed = false) }
    }
}

@Composable
fun ChangesPane(
    controller: ChangesController,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val ui by controller.ui.collectAsState()
    var showingDiff by remember { mutableStateOf(false) }
    Column(modifier.fillMaxWidth().background(WhelkTheme.colors.background).testTag("changes-pane")) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = WhelkSpacing.medium),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            Column(Modifier.weight(1f).padding(vertical = WhelkSpacing.small)) {
                LedgerLabel(text = stringResource(R.string.diff_changes_label))
                ui.set?.branch?.let { Text(it, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary) }
            }
            TextLink(text = stringResource(R.string.done), onClick = onDone)
        }
        HairlineDivider()
        val notARepo = ui.set?.let { it.branch == null && it.reason != null } == true
        AdaptiveWidth { expanded ->
            Column(Modifier.fillMaxSize()) {
                if (notARepo) {
                    NotARepoNotice(
                        busy = ui.busy,
                        onInit = controller::initialize,
                        modifier = Modifier.weight(1f),
                    )
                } else {
                    Box(Modifier.weight(1f)) {
                        if (expanded) {
                            Row(Modifier.fillMaxSize()) {
                                ChangeTree(
                                    ui,
                                    controller,
                                    Modifier.width(CONVERSATION_SIDEBAR_WIDTH).fillMaxHeight(),
                                ) {}
                                VerticalHairline()
                                ChangeDiff(ui, controller, Modifier.weight(1f))
                            }
                        } else if (showingDiff) {
                            Column(Modifier.fillMaxSize()) {
                                TextLink(
                                    text = stringResource(R.string.back),
                                    onClick = { showingDiff = false },
                                    modifier = Modifier.padding(horizontal = WhelkSpacing.medium),
                                )
                                ChangeDiff(ui, controller, Modifier.weight(1f))
                            }
                        } else {
                            ChangeTree(ui, controller, Modifier.fillMaxSize()) { showingDiff = true }
                        }
                    }
                    HairlineDivider()
                    BranchBar(ui, controller)
                    HairlineDivider()
                    CommitBar(ui, controller)
                }
            }
        }
    }
}

@Composable
private fun NotARepoNotice(
    busy: Boolean,
    onInit: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier.fillMaxWidth().padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Text(
            text = stringResource(R.string.changes_not_a_repo),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        OutlineButton(
            label = stringResource(R.string.changes_init),
            enabled = !busy,
            onClick = onInit,
        )
    }
}

@Composable
private fun BranchBar(
    ui: ChangesUi,
    controller: ChangesController,
) {
    Column(
        Modifier.fillMaxWidth().background(WhelkTheme.colors.background).padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        LedgerTextField(
            value = ui.refSearch,
            onValueChange = controller::setRefSearch,
            placeholder = stringResource(R.string.changes_find_branch),
            modifier = Modifier.testTag("ref-search"),
        )
        Column(
            Modifier.fillMaxWidth().heightIn(max = 140.dp).verticalScroll(rememberScrollState()),
        ) {
            ui.shownRefs.forEach { ref ->
                Row(
                    Modifier.fillMaxWidth().padding(vertical = WhelkSpacing.small),
                    horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                ) {
                    Text(
                        text = if (ref.current) "${ref.name} •" else ref.name,
                        style = WhelkTheme.type.data(13),
                        color = WhelkTheme.colors.foreground,
                        maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Text(ref.kind, style = WhelkTheme.type.data(11), color = WhelkTheme.colors.secondary)
                    if (ref.kind == "branch" && !ref.current) {
                        TextLink(
                            text = stringResource(R.string.changes_switch),
                            onClick = { controller.switchRef(ref.name) },
                            modifier = Modifier.testTag("switch-ref-${ref.name}"),
                            enabled = !ui.busy,
                        )
                    }
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            LedgerTextField(
                value = ui.newRefName,
                onValueChange = controller::setNewRefName,
                placeholder = stringResource(R.string.changes_new_branch_name),
                modifier = Modifier.weight(1f).testTag("new-ref-name"),
            )
            OutlineButton(
                label = stringResource(R.string.changes_new_branch),
                onClick = { controller.createRef(false) },
                enabled = !ui.busy && ui.newRefName.isNotBlank(),
                modifier = Modifier.testTag("create-branch"),
            )
            OutlineButton(
                label = stringResource(R.string.changes_new_worktree),
                onClick = { controller.createRef(true) },
                enabled = !ui.busy && ui.newRefName.isNotBlank(),
                modifier = Modifier.testTag("create-worktree"),
            )
        }
    }
}

@Composable
private fun ChangeTree(
    ui: ChangesUi,
    controller: ChangesController,
    modifier: Modifier,
    onOpenFile: () -> Unit,
) {
    if (ui.rows.isEmpty()) {
        val text =
            when {
                ui.loadFailed -> stringResource(R.string.changes_load_failed)
                ui.set != null -> ui.set.reason ?: stringResource(R.string.changes_none)
                else -> ""
            }
        Text(
            text,
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
            modifier = modifier.padding(WhelkSpacing.large),
        )
        return
    }
    LazyColumn(modifier) {
        items(ui.rows, key = { it.path }) { row ->
            val selected = row.path == ui.selected
            val rule = if (selected) WhelkTheme.colors.accent else Color.Transparent
            val weight = if (selected) FontWeight.Bold else FontWeight.Normal
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(IntrinsicSize.Min)
                    .background(if (selected) WhelkTheme.colors.background else WhelkTheme.colors.surface)
                    .padding(start = (row.depth.toInt() * 14).dp),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(rule))
                Text(
                    text = stageMark(row.stage),
                    style = WhelkTheme.type.data(14),
                    color = WhelkTheme.colors.accent,
                    modifier =
                        Modifier
                            .triStateToggleable(
                                toggleState(row.stage),
                                !ui.busy,
                                Role.Checkbox,
                            ) { controller.toggle(row) }
                            .padding(WhelkSpacing.small)
                            .testTag("stage-${row.path}"),
                )
                Text(
                    text = if (row.folder) "${row.name}/" else row.name,
                    style = WhelkTheme.type.data(13).copy(fontWeight = weight),
                    color = WhelkTheme.colors.foreground,
                    maxLines = 1,
                    overflow = TextOverflow.MiddleEllipsis,
                    modifier =
                        Modifier
                            .weight(1f)
                            .clickable(role = Role.Button) {
                                controller.select(row)
                                if (!row.folder) onOpenFile()
                            }.padding(vertical = WhelkSpacing.small)
                            .testTag("change-${row.path}"),
                )
                Text(
                    row.status,
                    style = WhelkTheme.type.data(11),
                    color = WhelkTheme.colors.secondary,
                    modifier = Modifier.padding(WhelkSpacing.small),
                )
            }
        }
    }
}

@Composable
private fun VerticalHairline() =
    Box(Modifier.width(WhelkSpacing.hairline).fillMaxHeight().background(WhelkTheme.colors.hairline))

private fun toggleState(stage: StageState) =
    when (stage) {
        StageState.STAGED -> ToggleableState.On
        StageState.PARTIAL -> ToggleableState.Indeterminate
        StageState.UNSTAGED -> ToggleableState.Off
    }

private fun stageMark(stage: StageState) =
    when (stage) {
        StageState.STAGED -> "[x]"
        StageState.PARTIAL -> "[-]"
        StageState.UNSTAGED -> "[ ]"
    }

@Composable
private fun ChangeDiff(
    ui: ChangesUi,
    controller: ChangesController,
    modifier: Modifier,
) {
    val scroll = modifier.fillMaxHeight().verticalScroll(rememberScrollState())
    Column(scroll.horizontalScroll(rememberScrollState())) {
        val patch = ui.diff ?: return@Column
        val hunks = splitHunks(patch)
        if (hunks.isEmpty()) {
            PatchText(patch)
            return@Column
        }
        hunks.forEach { hunk ->
            Row(
                Modifier.fillMaxWidth().padding(vertical = WhelkSpacing.small),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium, Alignment.End),
            ) {
                TextLink(
                    text = stringResource(R.string.changes_accept_hunk),
                    onClick = { controller.acceptHunk(hunk.index) },
                    modifier = Modifier.testTag("accept-hunk-${hunk.index}"),
                    enabled = !ui.busy,
                )
                TextLink(
                    text = stringResource(R.string.changes_reject_hunk),
                    onClick = { controller.rejectHunk(hunk.index) },
                    modifier = Modifier.testTag("reject-hunk-${hunk.index}"),
                    enabled = !ui.busy,
                )
            }
            val start = hunk.patch.indexOf(hunk.header).coerceAtLeast(0)
            PatchText(hunk.patch.substring(start))
        }
    }
}

@Composable
private fun CommitBar(
    ui: ChangesUi,
    controller: ChangesController,
) {
    Column(
        Modifier.fillMaxWidth().background(WhelkTheme.colors.surface).padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        ui.status?.let {
            Text(
                it,
                style = WhelkTheme.type.ui(13),
                color = if (ui.failed) WhelkTheme.colors.failure else WhelkTheme.colors.foreground,
                modifier = Modifier.testTag("changes-status"),
            )
        }
        LedgerTextField(
            value = ui.message,
            onValueChange = controller::setMessage,
            placeholder = stringResource(R.string.changes_commit_message),
            modifier = Modifier.testTag("commit-message"),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            OutlineButton(
                label = stringResource(R.string.changes_commit),
                onClick = controller::commit,
                enabled = !ui.busy && ui.message.isNotBlank(),
                modifier = Modifier.testTag("commit-button"),
            )
            OutlineButton(
                label = stringResource(R.string.changes_update),
                onClick = controller::update,
                enabled = !ui.busy,
                modifier = Modifier.testTag("update-upstream-button"),
            )
            OutlineButton(
                label = stringResource(R.string.waiting_label_open_pr),
                onClick = controller::openPullRequest,
                enabled = !ui.busy,
                modifier = Modifier.testTag("open-pr-button"),
            )
        }
    }
}
