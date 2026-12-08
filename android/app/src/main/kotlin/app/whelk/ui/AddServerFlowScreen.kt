package app.whelk.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import app.whelk.R
import app.whelk.core.adapter.Dialect
import app.whelk.core.discovery.LocalServerDiscovery
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.seat.JoinOutcome
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.ManagedNotice
import app.whelk.ui.components.TextLink
import app.whelk.ui.sync.QrScanSection
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.whelk_core.ConnectionCode
import uniffi.whelk_core.PairingCode
import uniffi.whelk_core.PairingProblem
import uniffi.whelk_core.SeatInvite
import uniffi.whelk_core.decodeConnectionCode

enum class CodeRoute {
    SEAT_INVITE,
    ROSTER,
    SEAT_CODE,
    PROBLEM,
}

/**
 * Decide where a pasted or scanned code goes. A seat invite joins a seat. A
 * roster code adds servers. A bare code joins a seat on the Whelk Server that
 * is already paired. Anything else is a problem the person reads.
 */
fun routeForCode(
    isSeatInvite: Boolean,
    decodesAsRoster: Boolean,
    looksLikeLink: Boolean,
    hasWhelkServer: Boolean,
): CodeRoute =
    when {
        isSeatInvite -> CodeRoute.SEAT_INVITE
        decodesAsRoster -> CodeRoute.ROSTER
        !looksLikeLink && hasWhelkServer -> CodeRoute.SEAT_CODE
        else -> CodeRoute.PROBLEM
    }

private sealed interface Stage {
    data object Home : Stage

    data class Address(
        val address: String?,
        val kind: ServerKind?,
        val dialect: Dialect?,
        val autoTest: Boolean,
    ) : Stage

    data class Roster(
        val raw: String,
    ) : Stage

    data class Seat(
        val invite: SeatInvite?,
        val code: String,
    ) : Stage
}

@Composable
fun AddServerFlowScreen(
    test: ConnectionTest,
    onTest: (ServerConfig, String?) -> Unit,
    onSave: (ServerConfig, String?) -> Unit,
    onResetTest: () -> Unit,
    onApplyRoster: suspend (PairingCode) -> List<String>,
    seatInvite: SeatInvite?,
    whelkServer: ServerConfig?,
    ensureSeatServer: suspend (SeatInvite) -> ServerConfig?,
    onSeatJoin: suspend (ServerConfig, String, String) -> JoinOutcome,
    discover: suspend () -> List<LocalServerDiscovery.Candidate>,
    onBack: () -> Unit,
    onFinished: () -> Unit,
    modifier: Modifier = Modifier,
    initialCode: String? = null,
    lockedNotice: String? = null,
    cloudNotice: String? = null,
) {
    var stage by remember { mutableStateOf<Stage>(Stage.Home) }
    var codeText by remember { mutableStateOf(initialCode.orEmpty()) }
    var codeError by remember { mutableStateOf<PairingProblem?>(null) }
    var scanning by remember { mutableStateOf(false) }
    var didScan by remember { mutableStateOf(false) }
    var scanned by remember { mutableStateOf<List<LocalServerDiscovery.Candidate>>(emptyList()) }
    val scope = rememberCoroutineScope()

    fun continueFromCode(raw: String) {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return
        codeError = null
        // One front door: whelk-core folds the seat and pairing codes into one
        // decode, so a single field accepts either and never guesses.
        val connection = decodeConnectionCode(trimmed)
        val invite = (connection as? ConnectionCode.Seat)?.invite
        val problem = (connection as? ConnectionCode.Unrecognized)?.problem
        when (
            routeForCode(
                isSeatInvite = connection is ConnectionCode.Seat,
                decodesAsRoster = connection is ConnectionCode.Pairing,
                looksLikeLink = trimmed.lowercase().startsWith("whelk://"),
                hasWhelkServer = whelkServer != null,
            )
        ) {
            CodeRoute.SEAT_INVITE -> stage = Stage.Seat(invite, invite?.code.orEmpty())
            CodeRoute.ROSTER -> stage = Stage.Roster(trimmed)
            CodeRoute.SEAT_CODE -> stage = Stage.Seat(null, trimmed)
            CodeRoute.PROBLEM -> codeError = problem ?: PairingProblem.Malformed
        }
    }

    fun lookForServers() {
        scanning = true
        didScan = false
        scanned = emptyList()
        scope.launch {
            scanned = discover()
            scanning = false
            didScan = true
        }
    }

    LaunchedEffect(Unit) {
        when {
            seatInvite != null -> stage = Stage.Seat(seatInvite, seatInvite.code)
            !initialCode.isNullOrBlank() -> continueFromCode(initialCode)
            else -> lookForServers()
        }
    }

    BackHandler(enabled = stage != Stage.Home) {
        onResetTest()
        stage = Stage.Home
    }

    when (val current = stage) {
        is Stage.Address ->
            AddServerScreen(
                test = test,
                onTest = onTest,
                onSave = onSave,
                onBack = {
                    onResetTest()
                    stage = Stage.Home
                },
                initialKind = current.kind,
                initialDialect = current.dialect,
                initialAddress = current.address,
                autoTest = current.autoTest,
                cloudNotice = cloudNotice,
            )

        is Stage.Roster ->
            RosterApplyScreen(
                rawCode = current.raw,
                onApply = onApplyRoster,
                onDone = onFinished,
                onBack = { stage = Stage.Home },
            )

        is Stage.Seat ->
            SeatJoinScreen(
                invite = current.invite,
                whelkServer = whelkServer,
                ensureServer = ensureSeatServer,
                onJoin = onSeatJoin,
                onDone = onFinished,
                onBack = { stage = Stage.Home },
                initialCode = current.code,
            )

        Stage.Home ->
            FlowHome(
                modifier = modifier,
                scanning = scanning,
                didScan = didScan,
                scanned = scanned,
                codeText = codeText,
                codeError = codeError,
                onCodeChange = {
                    codeText = it
                    codeError = null
                },
                onLookAgain = ::lookForServers,
                onPickDiscovered = { candidate ->
                    onResetTest()
                    val whelk = candidate.kind == LocalServerDiscovery.KIND_WHELK_SERVER
                    stage =
                        Stage.Address(
                            address = candidate.baseUrl,
                            kind = if (whelk) ServerKind.WHELK_DAEMON else ServerKind.OPENAI_COMPAT,
                            dialect = if (whelk) null else Dialect.fromWire(candidate.kind),
                            autoTest = true,
                        )
                },
                onScan = { continueFromCode(it) },
                onContinue = { continueFromCode(codeText) },
                onAddKind = { kind, dialect ->
                    onResetTest()
                    stage = Stage.Address(address = null, kind = kind, dialect = dialect, autoTest = false)
                },
                onBack = onBack,
                lockedNotice = lockedNotice,
                cloudNotice = cloudNotice,
            )
    }
}

@Composable
private fun FlowHome(
    modifier: Modifier,
    scanning: Boolean,
    didScan: Boolean,
    scanned: List<LocalServerDiscovery.Candidate>,
    codeText: String,
    codeError: PairingProblem?,
    onCodeChange: (String) -> Unit,
    onLookAgain: () -> Unit,
    onPickDiscovered: (LocalServerDiscovery.Candidate) -> Unit,
    onScan: (String) -> Unit,
    onContinue: () -> Unit,
    onAddKind: (ServerKind, Dialect?) -> Unit,
    onBack: () -> Unit,
    lockedNotice: String?,
    cloudNotice: String?,
) {
    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState()),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                text = stringResource(R.string.settings_add_server),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
        if (lockedNotice != null) {
            ManagedNotice(lockedNotice, tag = "add-server-managed")
            return@Column
        }

        // Region 1: on your network.
        LedgerLabel(stringResource(R.string.local_servers_title), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            TextLink(
                text =
                    if (scanning) {
                        stringResource(R.string.add_flow_network_looking)
                    } else {
                        stringResource(R.string.add_flow_network_look_again)
                    },
                enabled = !scanning,
                onClick = onLookAgain,
                modifier = Modifier.testTag("scan-servers-button"),
            )
            scanned.forEach { candidate ->
                Text(
                    text = candidate.name,
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
                            .clickable(role = Role.Button) { onPickDiscovered(candidate) }
                            .padding(WhelkSpacing.medium),
                )
            }
            if (didScan && scanned.isEmpty() && !scanning) {
                Text(
                    text = stringResource(R.string.add_flow_network_empty),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
        }
        HairlineDivider()

        // Region 2: have a code?
        LedgerLabel(stringResource(R.string.add_flow_code_label), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            QrScanSection(onScan = onScan)
            LedgerTextField(
                value = codeText,
                onValueChange = onCodeChange,
                placeholder = stringResource(R.string.add_flow_code_placeholder),
                mono = true,
                singleLine = false,
                keyboardType = KeyboardType.Uri,
                modifier = Modifier.fillMaxWidth().testTag("pairing-blob-field"),
            )
            app.whelk.ui.components.AccentButton(
                label = stringResource(R.string.add_flow_code_continue),
                enabled = codeText.isNotBlank(),
                onClick = onContinue,
                modifier = Modifier.testTag("pair-button"),
            )
            codeError?.let {
                Text(
                    text = codeSentence(it),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.failure,
                    modifier = Modifier.testTag("pairing-error"),
                )
            }
            Text(
                text = stringResource(R.string.add_flow_code_footer),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        // Region 3: by address.
        LedgerLabel(stringResource(R.string.add_flow_address_label), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        KindRow(
            title = stringResource(R.string.add_server_whelk),
            testTag = "add-address-whelk",
        ) { onAddKind(ServerKind.WHELK_DAEMON, null) }
        HairlineDivider()
        KindRow(
            title = stringResource(R.string.add_flow_kind_runtime),
            testTag = "add-address-runtime",
        ) { onAddKind(ServerKind.OPENAI_COMPAT, Dialect.LM_STUDIO) }
        HairlineDivider()
        if (cloudNotice == null) {
            KindRow(
                title = stringResource(R.string.add_flow_kind_cloud),
                testTag = "add-address-cloud",
            ) { onAddKind(ServerKind.ANTHROPIC, null) }
        } else {
            ManagedNotice(cloudNotice, tag = "add-address-cloud-managed")
        }
        HairlineDivider()
        KindRow(
            title = stringResource(R.string.add_flow_kind_opencode),
            testTag = "add-address-opencode",
        ) { onAddKind(ServerKind.OPENCODE, null) }
        HairlineDivider()
        Text(
            text = stringResource(R.string.add_flow_address_footer),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
    }
}

@Composable
private fun KindRow(
    title: String,
    testTag: String,
    onClick: () -> Unit,
) {
    LedgerRow(selected = false, onClick = onClick, role = Role.Button, modifier = Modifier.testTag(testTag)) {
        Text(
            text = title,
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@Composable
private fun codeSentence(problem: PairingProblem): String =
    when (problem) {
        is PairingProblem.UnsupportedVersion -> stringResource(R.string.pair_unsupported_version)
        is PairingProblem.NoUsableUrl -> stringResource(R.string.pair_no_usable_url)
        is PairingProblem.UnsupportedKind -> stringResource(R.string.pair_unsupported_kind, problem.kind)
        is PairingProblem.CloudKeyInCode -> stringResource(R.string.pair_cloud_key)
        is PairingProblem.TooManyEntries -> stringResource(R.string.pair_too_many)
        is PairingProblem.Malformed -> stringResource(R.string.pair_malformed)
    }

/** Localhost and LAN discovery for the guided flow, a Whelk Server first. */
suspend fun discoverLocalServers(): List<LocalServerDiscovery.Candidate> =
    withContext(Dispatchers.IO) {
        val onThisDevice =
            LocalServerDiscovery.sweep(
                LocalServerDiscovery.THIS_DEVICE,
                LocalServerDiscovery.httpProbe,
                LocalServerDiscovery.httpIdentity,
            )
        val onLan = LocalServerDiscovery.sweepLan(LocalServerDiscovery.lanIdentity)
        (onThisDevice + onLan)
            .distinctBy { it.baseUrl }
            .sortedByDescending { it.kind == LocalServerDiscovery.KIND_WHELK_SERVER }
    }
