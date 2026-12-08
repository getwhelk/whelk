package app.whelk.ui

import android.content.Context
import android.text.format.Formatter
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import app.whelk.R
import app.whelk.core.storage.SecretStore
import app.whelk.models.HealthState
import app.whelk.models.ModelsAccess
import app.whelk.models.OperatorModels
import app.whelk.models.PullProgress
import app.whelk.models.ServerHealth
import app.whelk.models.ServerModels
import app.whelk.models.TransportFailure
import app.whelk.models.UpdateStatus
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.StatusDot
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

const val MODEL_MANAGEMENT_TAG = "model-management"
const val MODEL_READ_ONLY_TAG = "model-read-only"
const val UPDATE_AVAILABLE_TAG = "update-available"

private const val PULL_POLL_MILLIS = 2_000L

private data class Loaded(
    val health: HealthState,
    val access: ModelsAccess,
    val available: List<String>,
    val update: UpdateStatus?,
)

@Composable
fun ServerHealthPanel(
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
    modifier: Modifier = Modifier,
) {
    var expanded by remember { mutableStateOf(false) }
    var round by remember { mutableIntStateOf(0) }
    var loaded by remember { mutableStateOf<Loaded?>(null) }
    var operator by remember { mutableStateOf<OperatorModels?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var pendingDelete by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val switchSavedTemplate = stringResource(R.string.models_switch_saved)
    val budgetInvalidMsg = stringResource(R.string.models_budget_invalid)
    val budgetSavedMsg = stringResource(R.string.models_budget_saved)

    LaunchedEffect(expanded, round) {
        if (!expanded) return@LaunchedEffect
        loaded = null
        val result =
            withContext(Dispatchers.IO) {
                val client = ServerModels(baseUrl, secrets.apiKey(serverId))
                val access = client.access()
                val available = runCatching { client.available() }.getOrDefault(emptyList())
                val update = if (access is ModelsAccess.Operator) client.update() else null
                Loaded(client.health(), access, available, update)
            }
        loaded = result
        operator = (result.access as? ModelsAccess.Operator)?.models
    }

    val running = operator?.pulls?.any { it.running } == true
    LaunchedEffect(running) {
        while (running) {
            delay(PULL_POLL_MILLIS)
            val fresh =
                withContext(Dispatchers.IO) {
                    runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).refresh() }.getOrNull()
                }
            if (fresh != null) operator = fresh
        }
    }

    fun act(
        done: String?,
        block: ServerModels.() -> Unit,
    ) {
        scope.launch {
            failure = null
            notice = null
            val outcome =
                withContext(Dispatchers.IO) {
                    runCatching {
                        val client = ServerModels(baseUrl, secrets.apiKey(serverId))
                        client.block()
                        client.refresh()
                    }
                }
            outcome
                .onSuccess {
                    operator = it
                    notice = done
                }.onFailure { failure = describe(context, it) }
        }
    }

    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        TextLink(
            text = stringResource(if (expanded) R.string.health_hide else R.string.health_show),
            onClick = { expanded = !expanded },
        )
        if (expanded) {
            val current = loaded
            if (current == null) {
                Text(
                    text = stringResource(R.string.health_checking),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.secondary,
                )
            } else {
                HealthBlock(current.health, context) { round++ }
                current.update?.let { UpdateLines(it) }
                ModelsSection(
                    access = current.access,
                    operator = operator,
                    available = current.available,
                    notice = notice,
                    failure = failure,
                    onPull = { repo, quant -> act(null) { pull(repo, quant) } },
                    onSwitch = { repo ->
                        act(switchSavedTemplate.format(repo)) { switchTo(repo) }
                    },
                    onDelete = { pendingDelete = it },
                    onBudget = { value ->
                        val parsed = ServerModels.budgetValue(value)
                        if (parsed == null) {
                            failure = budgetInvalidMsg
                        } else {
                            act(budgetSavedMsg) { setBudget(parsed) }
                        }
                    },
                )
            }
        }
    }
    pendingDelete?.let { repo ->
        DeleteModelDialog(
            repo = repo,
            onConfirm = {
                pendingDelete = null
                act(null) { delete(repo) }
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

private fun describe(
    context: Context,
    problem: Throwable,
): String =
    (problem as? TransportFailure)?.error?.userMessage(context)
        ?: context.getString(app.whelk.core.R.string.error_network_other)

@Composable
private fun HealthBlock(
    state: HealthState,
    context: Context,
    onRetry: () -> Unit,
) {
    when (state) {
        is HealthState.Up -> HealthFacts(state.health, context)
        is HealthState.Down -> {
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                StatusDot(
                    color = WhelkTheme.colors.failure,
                    modifier = Modifier.padding(top = 6.dp),
                )
                Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
                    Text(
                        text = stringResource(if (state.answers) R.string.health_answers else R.string.health_down),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                    Text(
                        text = state.error.userMessage(context),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                    if (!state.answers) {
                        Text(
                            text = stringResource(R.string.health_locked_fix),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    }
                }
            }
        }
    }
    OutlineButton(label = stringResource(R.string.health_retry), onClick = onRetry)
}

@Composable
private fun UpdateLines(update: UpdateStatus) {
    if (update.available) {
        Text(
            text = stringResource(R.string.health_update_available, update.latest),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.testTag(UPDATE_AVAILABLE_TAG),
        )
        Text(
            text = stringResource(R.string.health_update_note),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
    }
    Text(
        text =
            stringResource(
                if (update.autoUpdate) R.string.health_auto_update_on else R.string.health_auto_update_off,
            ),
        style = WhelkTheme.type.data(12),
        color = WhelkTheme.colors.secondary,
    )
}

@Composable
private fun HealthFacts(
    health: ServerHealth,
    context: Context,
) {
    Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
        StatusDot(color = WhelkTheme.colors.success, modifier = Modifier.padding(top = 6.dp))
        Text(
            text = stringResource(R.string.health_reachable),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
    }
    Text(
        text =
            when {
                health.modelReady && health.model != null -> stringResource(R.string.health_model_ready, health.model)
                health.modelReady -> stringResource(R.string.health_model_ready_unnamed)
                else -> health.modelGap ?: stringResource(R.string.health_model_not_ready)
            },
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
    )
    val facts =
        listOfNotNull(
            health.version?.let { stringResource(R.string.health_version, it) },
            health.channel?.let { stringResource(R.string.health_channel, it) },
        )
    facts.forEach {
        Text(text = it, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
    }
    health.disk?.let { disk ->
        Text(
            text =
                stringResource(
                    R.string.health_disk,
                    Formatter.formatShortFileSize(context, disk.modelsBytes),
                    Formatter.formatShortFileSize(context, disk.freeBytes),
                ),
            style = WhelkTheme.type.data(12),
            color = WhelkTheme.colors.secondary,
        )
        Text(
            text =
                disk.budgetBytes?.let {
                    stringResource(R.string.health_disk_budget, Formatter.formatShortFileSize(context, it))
                } ?: stringResource(R.string.health_disk_no_budget),
            style = WhelkTheme.type.data(12),
            color = WhelkTheme.colors.secondary,
        )
    }
}

@Composable
private fun ModelsSection(
    access: ModelsAccess,
    operator: OperatorModels?,
    available: List<String>,
    notice: String?,
    failure: String?,
    onPull: (String, String) -> Unit,
    onSwitch: (String) -> Unit,
    onDelete: (String) -> Unit,
    onBudget: (String) -> Unit,
) {
    HairlineDivider()
    LedgerLabel(stringResource(R.string.models_title))
    when (access) {
        ModelsAccess.Member -> {
            Column(
                Modifier.testTag(MODEL_READ_ONLY_TAG),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
            ) {
                if (available.isEmpty()) {
                    Text(
                        text = stringResource(R.string.models_none_available),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.secondary,
                    )
                }
                available.forEach {
                    Text(text = it, style = WhelkTheme.type.data(13), color = WhelkTheme.colors.foreground)
                }
                Text(
                    text = stringResource(R.string.models_member_note),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        is ModelsAccess.Operator ->
            OperatorModelsBlock(
                models = operator ?: access.models,
                available = available,
                notice = notice,
                failure = failure,
                onPull = onPull,
                onSwitch = onSwitch,
                onDelete = onDelete,
                onBudget = onBudget,
            )
    }
}

@Composable
private fun OperatorModelsBlock(
    models: OperatorModels,
    available: List<String>,
    notice: String?,
    failure: String?,
    onPull: (String, String) -> Unit,
    onSwitch: (String) -> Unit,
    onDelete: (String) -> Unit,
    onBudget: (String) -> Unit,
) {
    val context = LocalContext.current
    var repo by remember { mutableStateOf("") }
    var quant by remember { mutableStateOf("") }
    var budget by remember { mutableStateOf("") }
    Column(
        Modifier.testTag(MODEL_MANAGEMENT_TAG),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        models.activeModel?.let {
            Text(
                text = stringResource(R.string.models_active, it),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
        }
        notice?.let {
            Text(text = it, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
        }
        failure?.let {
            Text(text = it, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.failure)
        }
        LedgerLabel(stringResource(R.string.models_pulled))
        if (models.pulled.isEmpty()) {
            Text(
                text = stringResource(R.string.models_none_pulled),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
            )
        }
        models.pulled.forEach { model ->
            Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
                Text(text = model.repo, style = WhelkTheme.type.data(14), color = WhelkTheme.colors.foreground)
                Text(
                    text = "${model.commit.take(12)} · ${Formatter.formatShortFileSize(context, model.sizeBytes)}",
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.secondary,
                )
                Text(
                    text = stringResource(if (model.verified) R.string.models_verified else R.string.models_unverified),
                    style = WhelkTheme.type.ui(13),
                    color = if (model.verified) WhelkTheme.colors.success else WhelkTheme.colors.secondary,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                    if (model.repo != models.activeModel) {
                        OutlineButton(
                            label = stringResource(R.string.models_use),
                            onClick = { onSwitch(model.repo) },
                        )
                    }
                    OutlineButton(
                        label = stringResource(R.string.models_delete),
                        onClick = { onDelete(model.repo) },
                    )
                }
            }
        }
        models.pulls.filter { it.running || it.error != null }.forEach { PullRow(it) }
        val pulledRepos = models.pulled.map { it.repo }.toSet()
        val elsewhere = available.filterNot { it in pulledRepos }
        if (elsewhere.isNotEmpty()) {
            LedgerLabel(stringResource(R.string.models_available))
            elsewhere.forEach {
                Text(text = it, style = WhelkTheme.type.data(13), color = WhelkTheme.colors.foreground)
            }
        }
        LedgerLabel(stringResource(R.string.models_pull_title))
        LedgerTextField(
            value = repo,
            onValueChange = { repo = it },
            placeholder = stringResource(R.string.models_pull_repo_hint),
            mono = true,
        )
        LedgerTextField(
            value = quant,
            onValueChange = { quant = it },
            placeholder = stringResource(R.string.models_pull_quant_hint),
            mono = true,
        )
        OutlineButton(
            label = stringResource(R.string.models_pull),
            onClick = {
                onPull(repo, quant)
                repo = ""
                quant = ""
            },
            enabled = repo.isNotBlank(),
        )
        LedgerLabel(stringResource(R.string.models_budget_title))
        LedgerTextField(
            value = budget,
            onValueChange = { budget = it },
            placeholder = stringResource(R.string.models_budget_hint),
            keyboardType = KeyboardType.Number,
            mono = true,
        )
        OutlineButton(label = stringResource(R.string.save), onClick = { onBudget(budget) })
    }
}

@Composable
private fun PullRow(pull: PullProgress) {
    val context = LocalContext.current
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        if (pull.error != null) {
            Text(
                text = stringResource(R.string.models_pull_failed, pull.repo, pull.error),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
            )
        } else {
            Text(
                text =
                    stringResource(
                        R.string.models_pull_progress,
                        pull.repo,
                        Formatter.formatShortFileSize(context, pull.bytesDone),
                        Formatter.formatShortFileSize(context, pull.bytesTotal),
                    ),
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.foreground,
            )
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(WhelkSpacing.accentRule)
                    .background(WhelkTheme.colors.hairline),
            ) {
                Box(
                    Modifier
                        .fillMaxWidth(pull.fraction)
                        .height(WhelkSpacing.accentRule)
                        .clip(RectangleShape)
                        .background(WhelkTheme.colors.accent),
                )
            }
        }
    }
}

@Composable
private fun DeleteModelDialog(
    repo: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .background(WhelkTheme.colors.surface, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                .padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = stringResource(R.string.models_delete_title, repo),
                style = WhelkTheme.type.title(19),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text = stringResource(R.string.models_delete_body),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(label = stringResource(R.string.cancel), onClick = onDismiss)
                OutlineButton(label = stringResource(R.string.models_delete), onClick = onConfirm)
            }
        }
    }
}
