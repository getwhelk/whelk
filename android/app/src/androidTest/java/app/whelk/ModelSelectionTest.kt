package app.whelk

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.espresso.Espresso
import app.whelk.core.adapter.Dialect
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.storage.Preset
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.AddServerScreen
import app.whelk.ui.ConnectionTest
import app.whelk.ui.PresetsDetail
import app.whelk.ui.chat.ArmSheet
import app.whelk.ui.theme.WhelkTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.ApprovalRung

class ModelSelectionTest {
    @get:Rule val compose = createComposeRule()

    private val found =
        listOf(
            "qwen2.5-coder-32b",
            "llama-3.3-70b",
            "mistral-small",
        )

    private val addressField = "http://mac-studio.local:1234"

    private fun screen(
        test: ConnectionTest = ConnectionTest.Reachable(found),
        onSave: (ServerConfig) -> Unit = {},
    ) {
        compose.setContent {
            WhelkTheme {
                AddServerScreen(
                    test = test,
                    onTest = { _, _ -> },
                    onSave = { server, _ -> onSave(server) },
                    onBack = {},
                )
            }
        }
    }

    private fun enterAddress() {
        compose
            .onNode(hasText(Dialect.LM_STUDIO.displayName) and hasClickAction())
            .performScrollTo()
            .performClick()
        compose
            .onNode(hasSetTextAction() and hasAnyAncestor(hasContentDescription(addressField)))
            .performScrollTo()
            .performTextInput("http://127.0.0.1:1234")
        Espresso.closeSoftKeyboard()
        compose.waitForIdle()
    }

    @Test
    fun everyModelTheTestFoundIsOfferedByName() {
        screen()
        found.forEach { id ->
            compose.onNodeWithText(id).performScrollTo().assertIsDisplayed()
        }
    }

    @Test
    fun theChosenModelReachesTheSavedServer() {
        var saved: ServerConfig? = null
        screen(onSave = { saved = it })

        enterAddress()
        compose.onNodeWithText("llama-3.3-70b").performScrollTo().performClick()
        compose.onNodeWithText("Save").performScrollTo().performClick()

        assertEquals(
            "the model the person picked has to be the one that is saved",
            "llama-3.3-70b",
            saved?.defaultModel,
        )
        assertEquals(ServerKind.OPENAI_COMPAT, saved?.kind)
        assertEquals(Dialect.LM_STUDIO, saved?.dialect)
    }

    @Test
    fun savingWithoutChoosingRecordsTheModelThatWillAnswer() {
        var saved: ServerConfig? = null
        screen(onSave = { saved = it })

        enterAddress()
        compose.onNodeWithText("Save").performScrollTo().performClick()

        assertEquals(found.first(), saved?.defaultModel)
    }

    @Test
    fun retestingKeepsTheModelThePersonPicked() {
        var saved: ServerConfig? = null
        val test = mutableStateOf<ConnectionTest>(ConnectionTest.Reachable(found))
        compose.setContent {
            WhelkTheme {
                AddServerScreen(
                    test = test.value,
                    onTest = { _, _ -> },
                    onSave = { server, _ -> saved = server },
                    onBack = {},
                )
            }
        }

        enterAddress()
        compose.onNodeWithText("mistral-small").performScrollTo().performClick()

        compose.runOnUiThread { test.value = ConnectionTest.Running }
        compose.waitForIdle()
        compose.runOnUiThread { test.value = ConnectionTest.Reachable(found) }
        compose.waitForIdle()

        compose.onNodeWithText("Save").performScrollTo().performClick()

        assertEquals(
            "a re-test must not replace the model the person picked",
            "mistral-small",
            saved?.defaultModel,
        )
    }

    @Test
    fun nothingIsOfferedBeforeATestComesBack() {
        screen(test = ConnectionTest.Idle)
        compose.onNodeWithText("Default model").assertDoesNotExist()
    }

    private val armBackend =
        ServerConfig(
            id = "hub",
            name = "gpu-box",
            baseUrl = "http://gpu-box:41235",
            kind = ServerKind.WHELK_DAEMON,
            defaultModel = "qwen2.5-coder-32b",
            cachedModels = found.map { ModelInfo(id = it) },
        )

    @Test
    fun theArmSheetOffersTheChosenServersModels() {
        var armedWith: String? = null
        compose.setContent {
            WhelkTheme {
                ArmSheet(
                    onExposure = { null },
                    onMcpServers = { Result.success(emptyList()) },
                    onWorkspaces = { Result.success(emptyList()) },
                    backends = listOf(armBackend),
                    startingRung = ApprovalRung.WRITES,
                    onArm = { _, _, model, _, _, _ -> armedWith = model },
                    onCancel = {},
                )
            }
        }

        compose.onNodeWithText("mistral-small").performScrollTo().performClick()
        compose
            .onNode(hasSetTextAction() and hasAnyAncestor(hasContentDescription("~/Projects/whelk")))
            .performScrollTo()
            .performTextInput("~/w")
        compose.onNodeWithText("Add").performScrollTo().performClick()

        assertEquals("the model chosen in the sheet has to be the one armed", "mistral-small", armedWith)
    }

    @Test
    fun thePresetEditorOffersEveryKnownModel() {
        var saved: Preset? = null
        compose.setContent {
            WhelkTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    PresetsDetail(
                        presets = listOf(Preset(id = "p", name = "Reviewer")),
                        knownModels = found,
                        onStart = {},
                        onSave = { saved = it },
                        onDelete = {},
                        onShare = {},
                        onImport = {},
                    )
                }
            }
        }

        compose.onNodeWithText("Edit").performScrollTo().performClick()
        compose.onNodeWithText("llama-3.3-70b").performScrollTo().performClick()
        compose.onNodeWithText("Save").performScrollTo().performClick()

        assertEquals("llama-3.3-70b", saved?.modelId)
    }
}
