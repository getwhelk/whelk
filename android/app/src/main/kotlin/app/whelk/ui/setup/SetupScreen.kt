package app.whelk.ui.setup

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.Dialect
import app.whelk.core.adapter.OpenAICompatAdapter
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.ui.chat.displayMessage
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.LocalServers
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.ServerExposureNotice
import app.whelk.ui.components.TextLink
import app.whelk.ui.components.Tuck
import app.whelk.ui.components.isLargeText
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import uniffi.whelk_core.SetupHub
import uniffi.whelk_core.setupHubFallbacks
import uniffi.whelk_core.setupStepNumber

@Composable
fun SetupScreen(
    onFinished: (SetupState) -> Unit,
    modifier: Modifier = Modifier,
    initial: SetupState = SetupState(),
    onDevice: OnDevicePresence = OnDevicePresence.Absent,
    onPair: () -> Unit = {},
    onAddAgent: (String) -> Unit = {},
    failure: String? = null,
) {
    var state by remember { mutableStateOf(initial.preArmed(onDevice.available)) }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        SetupHeader(state)
        HairlineDivider()
        when (state.step) {
            SetupState.WELCOME_STEP ->
                WelcomeStep(
                    Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .padding(WhelkSpacing.large),
                )
            SetupState.ANSWER_STEP ->
                Column(
                    Modifier
                        .weight(1f)
                        .verticalScroll(rememberScrollState())
                        .padding(WhelkSpacing.large),
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                ) {
                    AnswerStep(state, onDevice, onPair, onAddAgent) { state = it }
                }
            else ->
                Column(
                    Modifier
                        .weight(1f)
                        .verticalScroll(rememberScrollState())
                        .padding(WhelkSpacing.large),
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                ) {
                    ReviewStep(state, failure)
                }
        }
        HairlineDivider()
        SetupFooter(
            state = state,
            onBack = { state = state.retreat() },
            onNext = {
                if (state.isLastStep || state.finishesFromAnswerStep) {
                    onFinished(state)
                } else {
                    state = state.advance()
                }
            },
        )
    }
}

@Composable
private fun SetupHeader(state: SetupState) {
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        val stepNumber = setupStepNumber(state.step).toInt()
        Text(
            stringResource(
                R.string.setup_step_counter,
                "%02d".format(stepNumber),
                "%02d".format(SetupState.STEP_COUNT),
            ),
            style = WhelkTheme.type.data(11),
            color = WhelkTheme.colors.secondary,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
            repeat(SetupState.STEP_COUNT) { index ->
                Spacer(
                    Modifier
                        .weight(1f)
                        .height(2.dp)
                        .background(
                            if (index < stepNumber) {
                                WhelkTheme.colors.foreground
                            } else {
                                WhelkTheme.colors.hairline
                            },
                        ),
                )
            }
        }
        Text(
            stringResource(stepTitle(state)),
            style = WhelkTheme.type.ui(20),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@StringRes
private fun stepTitle(state: SetupState): Int =
    when (state.step) {
        SetupState.WELCOME_STEP -> R.string.setup_title_welcome
        SetupState.ANSWER_STEP -> R.string.setup_title_answer
        else -> R.string.setup_title_start
    }

@Composable
private fun WelcomeStep(modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
        Box(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 64.dp)
                .weight(1f, fill = false),
            contentAlignment = Alignment.Center,
        ) {
            Tuck(width = 160.dp, modifier = Modifier.fillMaxHeight(), flexible = true)
        }
        Text(
            stringResource(R.string.setup_tagline),
            style = WhelkTheme.type.display(26),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            stringResource(R.string.setup_welcome_body),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        HairlineDivider()
        SetupPromise(
            stringResource(R.string.setup_promise_models_title),
            stringResource(R.string.setup_promise_models_detail),
        )
        SetupPromise(
            stringResource(R.string.setup_promise_agent_title),
            stringResource(R.string.setup_promise_agent_detail),
        )
        SetupPromise(
            stringResource(R.string.setup_promise_default_title),
            stringResource(R.string.setup_promise_default_detail),
        )
        Text(
            stringResource(R.string.setup_welcome_footer),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@Composable
private fun SetupPromise(
    title: String,
    detail: String,
) {
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.hairline)) {
        Text(
            title,
            style = WhelkTheme.type.ui(15).copy(fontWeight = FontWeight.SemiBold),
            color = WhelkTheme.colors.foreground,
        )
        Text(detail, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
    }
}

@Composable
private fun SetupFooter(
    state: SetupState,
    onBack: () -> Unit,
    onNext: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .padding(WhelkSpacing.large),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (!state.isFirstStep) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
        }
        Spacer(Modifier.weight(1f))
        val finishes = state.isLastStep || state.finishesFromAnswerStep
        AccentButton(
            label = stringResource(if (finishes) R.string.setup_open_whelk else R.string.setup_continue),
            onClick = onNext,
            enabled = state.canAdvance,
        )
    }
}

@Composable
private fun AnswerStep(
    state: SetupState,
    onDevice: OnDevicePresence,
    onPair: () -> Unit,
    onAddAgent: (String) -> Unit,
    onChange: (SetupState) -> Unit,
) {
    Prose(stringResource(R.string.setup_answer_intro))

    ServerSection(onPair)

    OtherWaysSection(state, onDevice, onChange)
    FallbackConfig(state, onChange)
    AgentBackendEntry(onAddAgent)
}

@Composable
private fun FallbackConfig(
    state: SetupState,
    onChange: (SetupState) -> Unit,
) {
    if (state.hub == SetupHub.PROVIDER_DIRECT) {
        AddressConfig(state, onChange)
    }

    if (state.hub == SetupHub.CLOUD_KEY) {
        Spacer(Modifier.height(WhelkSpacing.small))
        LedgerTextField(
            value = state.hubToken,
            onValueChange = { onChange(state.copy(hubToken = it)) },
            placeholder = stringResource(R.string.setup_cloud_key_hint),
            label = stringResource(R.string.setup_cloud_key_label),
            mono = true,
            keyboardType = KeyboardType.Password,
            modifier = Modifier.testTag("setup-cloud-key-field"),
        )
        Text(
            stringResource(R.string.setup_cloud_key_note),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@Composable
private fun AddressConfig(
    state: SetupState,
    onChange: (SetupState) -> Unit,
) {
    var test by remember { mutableStateOf<HubTest?>(null) }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val resources = LocalResources.current
    val direct = state.hub == SetupHub.PROVIDER_DIRECT

    Spacer(Modifier.height(WhelkSpacing.small))
    LedgerTextField(
        value = state.hubAddress,
        onValueChange = {
            test = null
            onChange(state.copy(hubAddress = it))
        },
        // lint-copy: not-user-facing an example address
        placeholder = if (direct) "localhost:1234" else "mac-studio.local:41235",
        label = stringResource(if (direct) R.string.setup_address_server else R.string.setup_hub_address),
        mono = true,
        keyboardType = KeyboardType.Uri,
    )

    ServerExposureNotice(state.hubAddress)

    LocalServers(state.hubAddress) { found, _ ->
        test = null
        onChange(state.copy(hubAddress = found))
    }

    Row(
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextLink(
            text = stringResource(if (test is HubTest.Testing) R.string.setup_testing else R.string.add_server_test),
            modifier = Modifier.testTag("setup-test-hub"),
            enabled = test !is HubTest.Testing,
            onClick = {
                test = HubTest.Testing
                scope.launch {
                    test = reach(context, resources, state, direct)
                }
            },
        )
        test.message()?.let {
            Text(
                text = it,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.testTag("setup-test-result"),
            )
        }
    }
}

sealed interface HubTest {
    data object Testing : HubTest

    data class Reached(
        val what: String,
    ) : HubTest

    data class Failed(
        val what: String,
    ) : HubTest
}

private fun HubTest?.message(): String? =
    when (this) {
        is HubTest.Reached -> what
        is HubTest.Failed -> what
        else -> null
    }

private suspend fun reach(
    context: android.content.Context,
    resources: android.content.res.Resources,
    state: SetupState,
    direct: Boolean,
): HubTest {
    val address = state.writtenServer?.baseUrl
    if (address == null) {
        return HubTest.Failed(
            resources.getString(
                if (state.hubAddress.isBlank()) R.string.setup_test_empty else R.string.setup_test_unreadable,
                if (direct) EXAMPLE_DIRECT_URL else EXAMPLE_HUB_URL,
            ),
        )
    }
    return runCatching {
        val what =
            if (direct) {
                val models = OpenAICompatAdapter(context, address, state.credential, Dialect.GENERIC).models()
                resources.getQuantityString(R.plurals.setup_test_reached_models, models.size, models.size)
            } else {
                val hub = WhelkHubAdapter(context, address, state.credential)
                val handshake = hub.handshake()
                hub.requireCompatible(handshake)
                resources.getString(R.string.setup_test_reached_hub, handshake.name, handshake.version).trim()
            }
        HubTest.Reached(what)
    }.getOrElse { failure ->
        HubTest.Failed(
            (failure as? AdapterException)
                ?.error
                ?.sessionError(context, null)
                ?.displayMessage(resources)
                ?: resources.getString(R.string.setup_test_no_answer),
        )
    }
}

@Composable
private fun ServerSection(onPair: () -> Unit) {
    Label(stringResource(R.string.add_server_whelk))
    Prose(stringResource(R.string.setup_run_server_detail))
    TextLink(
        text = stringResource(R.string.setup_pair),
        modifier = Modifier.testTag("setup-pair-button"),
        onClick = onPair,
    )
    Prose(stringResource(R.string.setup_pair_detail))
}

@Composable
private fun OtherWaysSection(
    state: SetupState,
    onDevice: OnDevicePresence,
    onChange: (SetupState) -> Unit,
) {
    Spacer(Modifier.height(WhelkSpacing.small))
    HairlineDivider()
    Label(stringResource(R.string.setup_other_ways))
    setupHubFallbacks(onDevice.available).forEach { option ->
        Choice(
            selected = state.hub == option,
            title = stringResource(hubTitle(option)),
            detail = stringResource(hubDetail(option)),
            testTag = noServerTag(option),
        ) { onChange(state.copy(hub = option)) }
    }
    if (onDevice is OnDevicePresence.Recoverable) {
        OnDeviceNotReadyRow(onDevice.reason)
    }
}

@Composable
private fun OnDeviceNotReadyRow(reason: String) {
    Column(
        Modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.surface)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
            .testTag("setup-on-device-not-ready")
            .padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(stringResource(R.string.setup_on_device_title), color = WhelkTheme.colors.foreground)
        Text(reason, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.foreground)
    }
}

@Composable
private fun AgentBackendEntry(onAddAgent: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    var address by remember { mutableStateOf("") }

    Spacer(Modifier.height(WhelkSpacing.small))
    TextLink(
        text = stringResource(R.string.setup_agent_title),
        onClick = { expanded = !expanded },
        modifier = Modifier.testTag("setup-agent-disclosure"),
        color = WhelkTheme.colors.secondary,
    )
    if (expanded) {
        Spacer(Modifier.height(WhelkSpacing.small))
        LedgerTextField(
            value = address,
            onValueChange = { address = it },
            // lint-copy: not-user-facing an example address
            placeholder = "http://mac-studio.local:4096",
            label = stringResource(R.string.setup_agent_field_label),
            mono = true,
            keyboardType = KeyboardType.Uri,
            modifier = Modifier.testTag("setup-agent-url-field"),
        )
        ServerExposureNotice(address)
        Spacer(Modifier.height(WhelkSpacing.small))
        AccentButton(
            label = stringResource(R.string.setup_agent_add),
            onClick = { onAddAgent(address) },
            enabled = SetupState.agentAddressReady(address),
            modifier = Modifier.testTag("setup-agent-url-add"),
        )
    }
}

@StringRes
private fun hubTitle(option: SetupHub): Int =
    when (option) {
        SetupHub.ON_DEVICE -> R.string.setup_on_device_title
        SetupHub.PROVIDER_DIRECT -> R.string.setup_provider_direct_title
        SetupHub.CLOUD_KEY -> R.string.setup_cloud_key_title
        SetupHub.THIS_MACHINE, SetupHub.DISCOVERED -> R.string.setup_hub_discovered_title
        SetupHub.MANUAL -> R.string.setup_hub_manual_title
    }

@StringRes
private fun hubDetail(option: SetupHub): Int =
    when (option) {
        SetupHub.ON_DEVICE -> R.string.setup_on_device_detail
        SetupHub.PROVIDER_DIRECT -> R.string.setup_provider_direct_detail
        SetupHub.CLOUD_KEY -> R.string.setup_cloud_key_detail
        SetupHub.THIS_MACHINE, SetupHub.DISCOVERED -> R.string.setup_hub_discovered_detail
        SetupHub.MANUAL -> R.string.setup_hub_manual_detail
    }

private fun noServerTag(option: SetupHub): String =
    when (option) {
        SetupHub.ON_DEVICE -> "setup-on-device-choice"
        SetupHub.CLOUD_KEY -> "setup-cloud-key-choice"
        else -> "setup-provider-direct-choice"
    }

@Composable
private fun ReviewStep(
    state: SetupState,
    failure: String?,
) {
    Prose(stringResource(R.string.setup_review_intro))
    Column(
        Modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.surface)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
            .padding(horizontal = WhelkSpacing.medium),
    ) {
        val stacked = isLargeText()
        state.summary.forEachIndexed { index, row ->
            val term = stringResource(row.term).uppercase()
            val detail = row.detail.resolve()
            if (stacked) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = WhelkSpacing.medium),
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
                ) {
                    Text(term, style = WhelkTheme.type.label(10), color = WhelkTheme.colors.secondary)
                    Text(detail, color = WhelkTheme.colors.foreground)
                    if (!row.applied) SealPill(stringResource(R.string.setup_noted))
                }
            } else {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = WhelkSpacing.medium),
                    horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                ) {
                    Text(
                        term,
                        style = WhelkTheme.type.label(10),
                        color = WhelkTheme.colors.secondary,
                        modifier = Modifier.width(112.dp),
                    )
                    Text(detail, color = WhelkTheme.colors.foreground)
                    if (!row.applied) {
                        Spacer(Modifier.weight(1f))
                        SealPill(stringResource(R.string.setup_noted))
                    }
                }
            }
            if (index < state.summary.size - 1) HairlineDivider()
        }
    }
    Text(
        stringResource(R.string.setup_review_defaults_note),
        style = WhelkTheme.type.ui(13),
        color = WhelkTheme.colors.foreground,
    )
    if (failure != null) {
        Text(failure, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.failure)
    }
}

@Composable
private fun SetupState.SetupText.resolve(): String =
    when (this) {
        is SetupState.SetupText.Resource -> stringResource(id)
        is SetupState.SetupText.Typed -> value
    }

private const val EXAMPLE_HUB_URL = "http://mac-studio.local:41235"
private const val EXAMPLE_DIRECT_URL = "http://localhost:1234"

@Composable
private fun Prose(text: String) {
    Text(text, color = WhelkTheme.colors.foreground)
}

@Composable
private fun Label(text: String) {
    Text(
        text.uppercase(),
        style = WhelkTheme.type.label(10),
        color = WhelkTheme.colors.secondary,
        modifier = Modifier.padding(top = WhelkSpacing.small),
    )
}

@Composable
private fun Choice(
    selected: Boolean,
    title: String,
    detail: String,
    testTag: String? = null,
    onClick: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .background(
                if (selected) WhelkTheme.colors.background else WhelkTheme.colors.surface,
            ).border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
            .selectable(selected = selected, onClick = onClick, role = Role.RadioButton)
            .then(if (testTag != null) Modifier.testTag(testTag) else Modifier)
            .padding(end = WhelkSpacing.medium),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Spacer(
            Modifier
                .width(2.dp)
                .heightIn(min = 56.dp)
                .background(if (selected) WhelkTheme.colors.accent else Color.Transparent),
        )
        Column(
            Modifier
                .weight(1f)
                .padding(vertical = WhelkSpacing.medium),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(title, color = WhelkTheme.colors.foreground)
            Text(detail, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.foreground)
        }
    }
}
