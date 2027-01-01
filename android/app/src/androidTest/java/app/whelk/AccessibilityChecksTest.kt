package app.whelk

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.accessibility.enableAccessibilityChecks
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.runComposeUiTest
import androidx.compose.ui.test.tryPerformAccessibilityChecks
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.PermissionOption
import app.whelk.core.event.PermissionOptionKind
import app.whelk.core.event.PermissionRequest
import app.whelk.core.event.ToolCallStatus
import app.whelk.core.event.ToolCallView
import app.whelk.core.image.ImageDialect
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.InMemorySecretStore
import app.whelk.core.storage.SearchResults
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.ServerUsage
import app.whelk.settings.WhelkSettings
import app.whelk.ui.ConnectorsScreen
import app.whelk.ui.ConversationListScreen
import app.whelk.ui.SeatJoinScreen
import app.whelk.ui.SettingsScreen
import app.whelk.ui.ShareServersScreen
import app.whelk.ui.WakeState
import app.whelk.ui.chat.ArmSheet
import app.whelk.ui.chat.ChatHeader
import app.whelk.ui.chat.PermissionCard
import app.whelk.ui.chat.ToolCallCard
import app.whelk.ui.setup.OnDevicePresence
import app.whelk.ui.setup.SetupScreen
import app.whelk.ui.sync.SyncLinkScreen
import app.whelk.ui.sync.SyncLinkViewModel
import app.whelk.ui.theme.WhelkTheme
import org.junit.Test
import uniffi.whelk_core.AppearanceChoice
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.RoutingPreference

@OptIn(ExperimentalTestApi::class)
class AccessibilityChecksTest {
    private fun ComposeUiTest.check(
        appearance: Appearance,
        content: @Composable () -> Unit,
    ) {
        enableAccessibilityChecks()
        setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, appearance.fontScale)) {
                WhelkTheme(dark = appearance.dark) { content() }
            }
        }
        onRoot().tryPerformAccessibilityChecks()
    }

    private data class Appearance(
        val dark: Boolean,
        val fontScale: Float,
    )

    private val appearances =
        listOf(false, true).flatMap { dark -> listOf(1f, 2f).map { Appearance(dark, it) } }

    private fun everyAppearance(
        then: ComposeUiTest.() -> Unit = {},
        content: @Composable () -> Unit,
    ) {
        appearances.forEach {
            runComposeUiTest {
                check(it, content)
                then()
            }
        }
    }

    private fun assertTouchTarget(node: SemanticsNodeInteraction) {
        node.assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp)
    }

    private fun atStandardTextSize(
        then: ComposeUiTest.() -> Unit = {},
        content: @Composable () -> Unit,
    ) {
        runComposeUiTest {
            check(Appearance(dark = false, fontScale = 1f), content)
            then()
        }
    }

    @Test
    fun theShareBackLinkIsAReachableTarget() =
        atStandardTextSize(then = { assertTouchTarget(onNodeWithText("Back")) }) {
            ShareServersScreen(
                onShare = {},
                withheldFromCode = emptyList(),
                onBack = {},
            )
        }

    @Test
    fun theSeatJoinBackLinkIsAReachableTarget() =
        atStandardTextSize(then = { assertTouchTarget(onNodeWithText("Back")) }) {
            SeatJoinScreen(
                invite = null,
                whelkServer = null,
                ensureServer = { null },
                onJoin = { _, _, _ -> error("not called") },
                onDone = {},
                onBack = {},
            )
        }

    @Test
    fun theSyncLinkBackLinkIsAReachableTarget() {
        val application =
            InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as Application
        val viewModel = SyncLinkViewModel(application)
        atStandardTextSize(then = { assertTouchTarget(onNodeWithText("Back")) }) {
            SyncLinkScreen(onDone = {}, onBack = {}, viewModel = viewModel)
        }
    }

    @Test
    fun theConnectorsLinksAreReachableTargets() =
        atStandardTextSize(then = {
            assertTouchTarget(onNodeWithText("Sign in on the server"))
            assertTouchTarget(onNodeWithTag("connector-access-write-gh"))
        }) {
            ConnectorsScreen(
                connectors =
                    listOf(
                        WhelkHubAdapter.ConnectorInfo(
                            id = "gh",
                            displayName = "GitHub",
                            badged = false,
                            enabled = true,
                            auth = "needs_auth",
                            access = "read",
                        ),
                    ),
                mcpServers = emptyList(),
                brought = WhelkHubAdapter.BroughtConnectors(gatewayEnabled = false, brought = emptyList()),
                catalogFailed = false,
                presetLeftOff = emptySet(),
                presetNotOffered = emptyList(),
                toggleError = null,
                onToggle = { _, _ -> },
                onDismissError = {},
                onSignIn = {},
                onAccess = { _, _ -> },
                authUrl = null,
                onDismissAuthUrl = {},
                onBack = {},
            )
        }

    @Test
    fun theSetupFlowPassesInEveryAppearance() {
        appearances.forEach { appearance ->
            runComposeUiTest {
                check(appearance) { SetupScreen(onFinished = {}, onDevice = OnDevicePresence.Absent) }
                onNodeWithText("Continue").performClick()
                onRoot().tryPerformAccessibilityChecks()
                onNodeWithText("Use a model server or provider directly").performScrollTo().performClick()
                onNodeWithText("Continue").performClick()
                onRoot().tryPerformAccessibilityChecks()
            }
        }
    }

    @Test
    fun theConversationListPassesInEveryAppearance() =
        everyAppearance {
            ConversationListScreen(
                conversations =
                    listOf(
                        Conversation(title = "Plan the week", pinned = true),
                        Conversation(title = "Fix the build", agentSessionId = "s1"),
                    ),
                onOpen = {},
                onNewChat = {},
                onSettings = {},
                onProjects = {},
                onHubSessions = {},
                onArtifacts = {},
                onTogglePin = {},
                onDelete = {},
                onRename = { _, _ -> },
                onSearch = { SearchResults() },
            )
        }

    @Test
    fun settingsPassesInEveryAppearance() {
        val settings = WhelkSettings(InstrumentationRegistry.getInstrumentation().targetContext)
        everyAppearance(then = {
            assertTouchTarget(onNodeWithText("Back"))
            assertTouchTarget(onNodeWithText("Remove"))
            listOf(
                "settings-licenses",
                "settings-usage-link",
                "settings-link-Documentation",
                "settings-link-Privacy",
                "settings-link-Get help",
            ).forEach { assertTouchTarget(onNodeWithTag(it)) }
        }) {
            SettingsScreen(
                servers =
                    listOf(
                        ServerConfig(
                            id = "hub",
                            name = "gpu-box",
                            baseUrl = "http://gpu-box:41234",
                            kind = ServerKind.WHELK_DAEMON,
                        ),
                    ),
                appearance = AppearanceChoice.SYSTEM,
                routing = RoutingPreference.entries.first(),
                onDeviceAvailability = null,
                onDeviceName = "",
                onDeviceInRoster = false,
                onAddOnDevice = {},
                onAppearanceChange = {},
                defaultSystemPrompt = "",
                onDefaultSystemPromptChange = {},
                onRoutingChange = {},
                onAddServer = {},
                onDeleteServer = {},
                canEditServers = true,
                serverUsage = { ServerUsage(conversations = 0, armed = 0) },
                onOpenUsage = {},
                onOpenLicenses = {},
                wakeState = WakeState.Off,
                onWakeToggle = {},
                haptics = true,
                onHapticsChange = {},
                imageServer = "",
                imageDialect = ImageDialect.entries.first(),
                imageModel = "",
                onImageServerChange = {},
                onImageDialectChange = {},
                onImageModelChange = {},
                onBack = {},
                secrets = InMemorySecretStore(),
                settings = settings,
            )
        }
    }

    @Test
    fun theChatHeaderPassesInEveryAppearance() =
        everyAppearance(then = { assertTouchTarget(onNodeWithText("Back")) }) {
            ChatHeader(
                title = "Plan the week",
                subtitle = "gpu-box",
                armed = false,
                cloud = false,
                harness = null,
                onBack = {},
                onChangesTapped = {},
                onShareMarkdown = {},
                onShareJson = {},
                onConnectors = null,
                onPluginStore = null,
                onRewind = null,
            )
        }

    @Test
    fun theArmSheetPassesInEveryAppearance() =
        everyAppearance {
            ArmSheet(
                onExposure = { null },
                onMcpServers = { Result.success(emptyList()) },
                onWorkspaces = { Result.success(emptyList()) },
                backends =
                    listOf(
                        ServerConfig(
                            id = "hub",
                            name = "gpu-box",
                            baseUrl = "http://gpu-box:41234",
                            kind = ServerKind.WHELK_DAEMON,
                        ),
                    ),
                startingRung = ApprovalRung.WRITES,
                onArm = { _, _, _, _, _, _ -> },
                onCancel = {},
            )
        }

    @Test
    fun anApprovalAndToolCallsPassAtDoubleTextSize() =
        everyAppearance {
            Column {
                PermissionCard(
                    request =
                        PermissionRequest(
                            requestId = "r1",
                            title = "Run swift test",
                            detail = "Runs the package tests in the workspace.",
                            options =
                                listOf(
                                    PermissionOption("once", "Allow once", PermissionOptionKind.ALLOW),
                                    PermissionOption("always", "Always allow", PermissionOptionKind.ALLOW_ALWAYS),
                                    PermissionOption("deny", "Deny", PermissionOptionKind.DENY),
                                ),
                        ),
                    onDecide = {},
                )
                ToolCallCard(ToolCallView(id = "t1", name = "read_file", status = ToolCallStatus.COMPLETED))
                ToolCallCard(ToolCallView(id = "t2", name = "run", status = ToolCallStatus.FAILED))
            }
        }
}
