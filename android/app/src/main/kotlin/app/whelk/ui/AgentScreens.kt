package app.whelk.ui

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.core.storage.SecretStore
import app.whelk.models.Agent
import app.whelk.models.AgentClient
import app.whelk.models.Habit
import app.whelk.models.HabitCadence
import app.whelk.models.MemoryEntry
import app.whelk.models.TransportFailure
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private fun agentFailure(
    context: Context,
    problem: Throwable,
): String =
    (problem as? TransportFailure)?.error?.userMessage(context)
        ?: context.getString(R.string.agent_unfinished)

@Composable
private fun ScreenScaffold(
    title: String,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(text = title, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
        }
        HairlineDivider()
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            content()
        }
    }
}

@Composable
private fun Note(
    text: String,
    color: androidx.compose.ui.graphics.Color = WhelkTheme.colors.secondary,
    modifier: Modifier = Modifier,
) {
    Text(text = text, style = WhelkTheme.type.ui(15), color = color, modifier = modifier)
}

@Composable
fun AgentListScreen(
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
    onOpenAgent: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loaded by remember { mutableStateOf(false) }
    var agents by remember { mutableStateOf<List<Agent>>(emptyList()) }
    var failure by remember { mutableStateOf<String?>(null) }
    var creating by remember { mutableStateOf(false) }
    var newName by remember { mutableStateOf("") }

    LaunchedEffect(baseUrl, serverId) {
        failure = null
        withContext(Dispatchers.IO) { runCatching { AgentClient(baseUrl, secrets.apiKey(serverId)).agents() } }
            .onSuccess { agents = it }
            .onFailure { failure = agentFailure(context, it) }
        loaded = true
    }

    ScreenScaffold(title = stringResource(R.string.agent_section_title), onBack = onBack, modifier = modifier) {
        when {
            !loaded -> Note(stringResource(R.string.health_checking))
            agents.isEmpty() ->
                Note(
                    stringResource(R.string.agent_none),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.testTag("agents-empty"),
                )
            else -> {
                LedgerLabel(stringResource(R.string.agent_section_title))
                agents.forEach { agent ->
                    AgentRow(agent) { onOpenAgent(agent.id) }
                    HairlineDivider()
                }
                Note(stringResource(R.string.agent_section_footer))
            }
        }

        LedgerLabel(stringResource(R.string.agent_add_header))
        LedgerTextField(
            value = newName,
            onValueChange = { newName = it },
            placeholder = stringResource(R.string.agent_new_name),
            modifier = Modifier.testTag("agent-new-name"),
        )
        OutlineButton(
            label = stringResource(R.string.agent_add),
            enabled = !creating && newName.isNotBlank(),
            onClick = {
                val name = newName.trim()
                if (name.isEmpty()) return@OutlineButton
                creating = true
                failure = null
                scope.launch {
                    withContext(Dispatchers.IO) {
                        runCatching { AgentClient(baseUrl, secrets.apiKey(serverId)).createAgent(name, "", "") }
                    }.onSuccess {
                        agents = agents + it
                        newName = ""
                    }.onFailure { failure = agentFailure(context, it) }
                    creating = false
                }
            },
            modifier = Modifier.testTag("agent-add"),
        )
        failure?.let {
            Note(it, color = WhelkTheme.colors.failure, modifier = Modifier.testTag("agents-error"))
        }
    }
}

@Composable
private fun AgentRow(
    agent: Agent,
    onClick: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .testTag("agent-row-${agent.id}")
            .padding(vertical = WhelkSpacing.listRowVertical),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        if (agent.mascot.isNotEmpty()) {
            Text(text = agent.mascot, style = WhelkTheme.type.data(14), color = WhelkTheme.colors.secondary)
        }
        TextLink(text = agent.name, onClick = onClick, color = WhelkTheme.colors.foreground)
    }
}

@Composable
fun AgentDetailsScreen(
    baseUrl: String,
    serverId: String,
    agentId: String,
    secrets: SecretStore,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var agent by remember { mutableStateOf<Agent?>(null) }
    var soul by remember { mutableStateOf("") }
    var savingSoul by remember { mutableStateOf(false) }
    var memory by remember { mutableStateOf<List<MemoryEntry>>(emptyList()) }
    var newMemory by remember { mutableStateOf("") }
    var habits by remember { mutableStateOf<List<Habit>>(emptyList()) }
    var failure by remember { mutableStateOf<String?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    val savedMessage = stringResource(R.string.agent_instructions_saved)
    val runningMessage = stringResource(R.string.agent_habit_running)

    fun <T> act(
        block: (AgentClient) -> T,
        onOk: (T) -> Unit,
    ) {
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { block(AgentClient(baseUrl, secrets.apiKey(serverId))) } }
                .onSuccess { onOk(it) }
                .onFailure { failure = agentFailure(context, it) }
        }
    }

    LaunchedEffect(baseUrl, serverId, agentId) {
        failure = null
        withContext(Dispatchers.IO) {
            runCatching {
                val client = AgentClient(baseUrl, secrets.apiKey(serverId))
                Triple(client.agent(agentId), client.memory(agentId), client.habits(agentId))
            }
        }.onSuccess { (loadedAgent, loadedMemory, loadedHabits) ->
            agent = loadedAgent
            soul = loadedAgent.soul
            memory = loadedMemory
            habits = loadedHabits
        }.onFailure { failure = agentFailure(context, it) }
    }

    ScreenScaffold(
        title = agent?.name ?: stringResource(R.string.agent_section_title),
        onBack = onBack,
        modifier = modifier,
    ) {
        LedgerLabel(stringResource(R.string.agent_instructions))
        LedgerTextField(
            value = soul,
            onValueChange = { soul = it },
            placeholder = stringResource(R.string.agent_instructions),
            singleLine = false,
            modifier = Modifier.testTag("agent-soul"),
        )
        OutlineButton(
            label = stringResource(R.string.agent_instructions_save),
            enabled = !savingSoul,
            onClick = {
                savingSoul = true
                failure = null
                notice = null
                act({ it.updateSoul(agentId, soul) }) {
                    notice = savedMessage
                    savingSoul = false
                }
            },
            modifier = Modifier.testTag("agent-soul-save"),
        )
        Note(stringResource(R.string.agent_instructions_footer))
        HairlineDivider()

        LedgerLabel(stringResource(R.string.agent_memory))
        if (memory.isEmpty()) {
            Note(stringResource(R.string.agent_memory_empty))
        } else {
            memory.forEach { entry ->
                Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
                    Note(entry.text, color = WhelkTheme.colors.foreground)
                    OutlineButton(
                        label = stringResource(R.string.setup_memory_forget),
                        onClick = {
                            act({ it.forgetMemory(agentId, entry.id) }) { removed ->
                                memory = memory.filterNot { removed.contains(it.id) }
                            }
                        },
                        modifier = Modifier.testTag("agent-memory-forget-${entry.id}"),
                    )
                }
            }
        }
        LedgerTextField(
            value = newMemory,
            onValueChange = { newMemory = it },
            placeholder = stringResource(R.string.agent_memory_new),
            modifier = Modifier.testTag("agent-memory-new"),
        )
        OutlineButton(
            label = stringResource(R.string.agent_memory_add),
            enabled = newMemory.isNotBlank(),
            onClick = {
                val text = newMemory.trim()
                if (text.isEmpty()) return@OutlineButton
                failure = null
                act({ it.addMemory(agentId, text) }) { entry ->
                    memory = listOf(entry) + memory
                    newMemory = ""
                }
            },
            modifier = Modifier.testTag("agent-memory-add"),
        )
        Note(stringResource(R.string.agent_memory_footer))
        HairlineDivider()

        LedgerLabel(stringResource(R.string.agent_habits))
        if (habits.isEmpty()) {
            Note(stringResource(R.string.agent_habits_empty))
        } else {
            habits.forEach { habit ->
                HabitRow(habit, onPause = { paused ->
                    act({ it.pauseHabit(agentId, habit.id, paused) }) { updated ->
                        habits = habits.map { if (it.id == habit.id) updated else it }
                    }
                }, onRun = {
                    failure = null
                    notice = null
                    act({ it.runHabit(agentId, habit.id) }) { notice = runningMessage }
                }, onForget = {
                    act({ it.forgetHabit(agentId, habit.id) }) { habits = habits.filterNot { it.id == habit.id } }
                })
            }
        }
        Note(stringResource(R.string.agent_habits_footer))

        failure?.let { Note(it, color = WhelkTheme.colors.failure, modifier = Modifier.testTag("agent-error")) }
        notice?.let { Note(it, color = WhelkTheme.colors.foreground, modifier = Modifier.testTag("agent-notice")) }
    }
}

@Composable
private fun HabitRow(
    habit: Habit,
    onPause: (Boolean) -> Unit,
    onRun: () -> Unit,
    onForget: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        Note(habit.prompt, color = WhelkTheme.colors.foreground)
        Text(
            text = cadenceLine(habit.cadence),
            style = WhelkTheme.type.data(12),
            color = WhelkTheme.colors.secondary,
        )
        habit.lastOutcome?.let { outcome ->
            Text(
                text = lastRunLine(outcome),
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.secondary,
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            OutlineButton(
                label = stringResource(if (habit.paused) R.string.agent_habit_resume else R.string.agent_habit_pause),
                onClick = { onPause(!habit.paused) },
                modifier = Modifier.testTag("agent-habit-pause-${habit.id}"),
            )
            OutlineButton(
                label = stringResource(R.string.agent_habit_run),
                onClick = onRun,
                modifier = Modifier.testTag("agent-habit-run-${habit.id}"),
            )
            OutlineButton(
                label = stringResource(R.string.setup_memory_forget),
                onClick = onForget,
                modifier = Modifier.testTag("agent-habit-forget-${habit.id}"),
            )
        }
    }
}

@Composable
private fun cadenceLine(cadence: HabitCadence): String =
    when (cadence.every) {
        "hourly" -> stringResource(R.string.agent_cadence_hourly)
        "daily" -> stringResource(R.string.agent_cadence_daily)
        "weekdays" -> stringResource(R.string.agent_cadence_weekdays)
        "weekly" -> stringResource(R.string.agent_cadence_weekly)
        else -> cadence.every
    }

@Composable
private fun lastRunLine(outcome: String): String =
    when (outcome) {
        "posted" -> stringResource(R.string.agent_last_posted)
        "quiet" -> stringResource(R.string.agent_last_quiet)
        "skipped" -> stringResource(R.string.agent_last_skipped)
        else -> outcome
    }
