package app.whelk.ui

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.ReviewedTool
import app.whelk.core.adapter.ToolDiffLine
import app.whelk.core.adapter.ToolReview
import app.whelk.core.adapter.ToolVersion
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.LocalDiffPalette
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

sealed interface ToolEdit {
    data class Enabled(
        val name: String,
        val on: Boolean,
    ) : ToolEdit

    data class Describe(
        val name: String,
        val text: String,
    ) : ToolEdit

    data class Rollback(
        val name: String,
        val version: Int,
    ) : ToolEdit
}

@Composable
fun ToolReviewScreen(
    load: suspend () -> Result<ToolReview>,
    change: suspend (ToolEdit) -> Result<ReviewedTool>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var review by remember { mutableStateOf(ToolReview()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var selected by remember { mutableStateOf<String?>(null) }
    val loadFailed = stringResource(R.string.tools_load_failed)
    val changeFailed = stringResource(R.string.tools_change_failed)

    suspend fun reload() {
        load()
            .onSuccess {
                review = it
                problem = null
            }.onFailure { problem = failureSentence(it, context, loadFailed) }
    }

    LaunchedEffect(Unit) { reload() }

    val apply: suspend (ToolEdit) -> String? = { edit ->
        change(edit).fold(
            {
                review = review.replacing(it)
                null
            },
            { failureSentence(it, context, changeFailed) },
        )
    }
    val tool = review.tools.firstOrNull { it.name == selected }

    BoxWithConstraints(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        if (maxWidth >= TWO_PANES) {
            Row(Modifier.fillMaxSize()) {
                ToolList(review, problem, selected, {
                    selected = it
                }, { scope.launch { reload() } }, onBack, Modifier.width(360.dp).fillMaxHeight())
                if (tool != null) {
                    ToolDetail(tool, apply, Modifier.weight(1f))
                } else {
                    Text(
                        stringResource(R.string.tools_pick),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.padding(WhelkSpacing.large),
                    )
                }
            }
        } else if (tool != null) {
            BackHandler { selected = null }
            Column {
                TextLink(
                    stringResource(R.string.back),
                    { selected = null },
                    Modifier.padding(horizontal = WhelkSpacing.large),
                )
                ToolDetail(tool, apply, Modifier.fillMaxSize())
            }
        } else {
            ToolList(
                review,
                problem,
                selected,
                { selected = it },
                { scope.launch { reload() } },
                onBack,
                Modifier.fillMaxSize(),
            )
        }
    }
}

private val TWO_PANES = 720.dp

private fun failureSentence(
    cause: Throwable,
    context: Context,
    fallback: String,
): String = (cause as? AdapterException)?.error?.userMessage(context) ?: fallback

@Composable
private fun ToolList(
    review: ToolReview,
    problem: String?,
    selected: String?,
    onSelect: (String) -> Unit,
    onRefresh: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier.verticalScroll(rememberScrollState())) {
        Row(Modifier.fillMaxWidth().padding(WhelkSpacing.large), verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.tools_title),
                style = WhelkTheme.type.title(20),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            TextLink(stringResource(R.string.done), onBack)
        }
        problem?.let {
            Text(
                it,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(WhelkSpacing.large),
            )
        }
        val (on, off) = review.tools.partition { it.enabled }
        ToolGroup(stringResource(R.string.tools_off), off, selected, onSelect)
        ToolGroup(stringResource(R.string.tools_on), on, selected, onSelect)
        LedgerLabel(stringResource(R.string.tools_sources), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        review.sources.forEach { source ->
            Column(
                Modifier.padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
            ) {
                Text(source.title, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
                Text(source.baseUrl, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
                if (source.drafting) {
                    Text(
                        stringResource(R.string.tools_drafting),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
            HairlineDivider()
        }
        Text(
            stringResource(R.string.tools_rule),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        OutlineButton(
            stringResource(R.string.tools_refresh),
            onRefresh,
            modifier = Modifier.padding(horizontal = WhelkSpacing.large),
        )
    }
}

@Composable
private fun ToolGroup(
    title: String,
    tools: List<ReviewedTool>,
    selected: String?,
    onSelect: (String) -> Unit,
) {
    if (tools.isEmpty()) return
    LedgerLabel(title, Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    tools.forEach { tool ->
        LedgerRow(selected = tool.name == selected, onClick = { onSelect(tool.name) }) {
            Column(Modifier.fillMaxWidth()) {
                Text(tool.name, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.foreground)
                Text(origin(tool), style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.secondary)
            }
        }
        HairlineDivider()
    }
}

@Composable
private fun origin(tool: ReviewedTool): String {
    val source =
        stringResource(
            if (tool.kind == ReviewedTool.OPENAPI_KIND) R.string.tools_kind_openapi else R.string.tools_kind_mcp,
        )
    return when (tool.reads) {
        true -> stringResource(R.string.tools_reads, source)
        false -> stringResource(R.string.tools_changes, source)
        null -> source
    }
}

@Composable
private fun ToolDetail(
    tool: ReviewedTool,
    apply: suspend (ToolEdit) -> String?,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    var draft by remember(tool.name, tool.version) { mutableStateOf(tool.description) }
    var problem by remember(tool.name) { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun run(edit: ToolEdit) {
        busy = true
        scope.launch {
            problem = apply(edit)
            busy = false
        }
    }

    Column(modifier.verticalScroll(rememberScrollState())) {
        Text(
            tool.name,
            style = WhelkTheme.type.data(13),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()
        LedgerRow(
            onClick = { if (!busy) run(ToolEdit.Enabled(tool.name, !tool.enabled)) },
            role = Role.Switch,
            checked = tool.enabled,
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.tools_enabled),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.weight(1f),
                )
                if (tool.enabled) SealPill(stringResource(R.string.tools_on))
            }
        }
        HairlineDivider()
        Text(
            stringResource(R.string.tools_enabled_note),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        LedgerLabel(stringResource(R.string.tools_description), Modifier.padding(horizontal = WhelkSpacing.large))
        LedgerTextField(
            value = draft,
            onValueChange = { draft = it },
            placeholder = "",
            singleLine = false,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        OutlineButton(
            stringResource(R.string.tools_save),
            { run(ToolEdit.Describe(tool.name, draft)) },
            enabled = !busy && draft.isNotBlank() && draft != tool.description,
            modifier = Modifier.padding(horizontal = WhelkSpacing.large),
        )
        problem?.let {
            Text(
                it,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(WhelkSpacing.large),
            )
        }
        LedgerLabel(stringResource(R.string.tools_versions), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        tool.versions.reversed().forEach { version ->
            VersionBlock(
                version,
                version.text == tool.description,
            ) { run(ToolEdit.Rollback(tool.name, version.version)) }
            HairlineDivider()
        }
    }
}

@Composable
private fun VersionBlock(
    version: ToolVersion,
    current: Boolean,
    onRollback: () -> Unit,
) {
    val palette = LocalDiffPalette.current
    val added = WhelkTheme.colors.diffAdded(palette)
    val removed = WhelkTheme.colors.diffRemoved(palette)
    Column(Modifier.padding(WhelkSpacing.large), verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        Text(heading(version), style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.secondary)
        version.diff.forEach { line ->
            val (mark, tint) =
                when (line.op) {
                    ToolDiffLine.ADDED -> "+" to added
                    ToolDiffLine.REMOVED -> "-" to removed
                    else -> " " to Color.Unspecified
                }
            Row {
                Text(
                    mark,
                    style = WhelkTheme.type.data(13),
                    color =
                        if (tint ==
                            Color.Unspecified
                        ) {
                            WhelkTheme.colors.secondary
                        } else {
                            tint
                        },
                    modifier = Modifier.width(16.dp),
                )
                Text(line.text, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
            }
        }
        if (!current) TextLink(stringResource(R.string.tools_rollback), onRollback)
    }
}

@Composable
private fun heading(version: ToolVersion): String {
    val at = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(version.at * 1000))
    return when (version.kind) {
        "origin" -> stringResource(R.string.tools_version_origin, version.version, at)
        "draft" -> stringResource(R.string.tools_version_draft, version.version, at)
        "rollback" -> stringResource(R.string.tools_version_rollback, version.version, version.from ?: 0, at)
        else -> stringResource(R.string.tools_version_edit, version.version, at)
    }
}
