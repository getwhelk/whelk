package app.whelk

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.unit.dp
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.chat.ArmSheet
import app.whelk.ui.theme.WhelkTheme
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.ApprovalRung

class ArmSheetLayoutTest {
    @get:Rule val compose = createComposeRule()

    private val backend =
        ServerConfig(
            id = "hub",
            name = "gpu-box",
            baseUrl = "http://gpu-box:41234",
            kind = ServerKind.WHELK_DAEMON,
        )

    private fun showAtKeyboardHeight() {
        compose.setContent {
            WhelkTheme {
                Box(Modifier.size(width = 411.dp, height = 260.dp)) {
                    Column(Modifier.fillMaxSize()) {
                        Box(Modifier.weight(1f).fillMaxWidth())
                        ArmSheet(
                            onExposure = { null },
                            onMcpServers = { Result.success(emptyList()) },
                            onWorkspaces = { Result.success(emptyList()) },
                            backends = listOf(backend),
                            startingRung = ApprovalRung.WRITES,
                            onArm = { _, _, _, _, _, _ -> },
                            onCancel = {},
                        )
                        Box(Modifier.height(56.dp).fillMaxWidth())
                    }
                }
            }
        }
    }

    @Test
    fun theArmButtonIsReachableWhenTheKeyboardIsUp() {
        showAtKeyboardHeight()
        compose.onNodeWithText("Arm").performScrollTo()
        compose.onNodeWithText("Arm").assertIsDisplayed()
    }

    @Test
    fun cancelIsReachableWhenTheKeyboardIsUp() {
        showAtKeyboardHeight()
        compose.onNodeWithText("Cancel").performScrollTo()
        compose.onNodeWithText("Cancel").assertIsDisplayed()
    }

    @Test
    fun bothFieldsAreReachableWhenTheKeyboardIsUp() {
        showAtKeyboardHeight()
        for (label in listOf("WORKSPACE ON THAT MACHINE", "MODEL (OPTIONAL)")) {
            compose.onNodeWithText(label).performScrollTo()
            compose.onNodeWithText(label).assertIsDisplayed()
        }
    }

    private fun showWithWorkspaces(workspaces: List<WhelkHubAdapter.KnownWorkspace>) {
        compose.setContent {
            WhelkTheme {
                ArmSheet(
                    onExposure = { null },
                    onMcpServers = { Result.success(emptyList()) },
                    onWorkspaces = { Result.success(workspaces) },
                    backends = listOf(backend),
                    startingRung = ApprovalRung.WRITES,
                    onArm = { _, _, _, _, _, _ -> },
                    onCancel = {},
                )
            }
        }
    }

    @Test
    fun theWorkspacePickerMarksTheConfiguredRowAndMovesOnChoice() {
        showWithWorkspaces(
            listOf(
                WhelkHubAdapter.KnownWorkspace("/srv/whelk", "configured"),
                WhelkHubAdapter.KnownWorkspace("/srv/other", "recent"),
            ),
        )

        compose.onNodeWithTag("arm-workspace-option-/srv/whelk").performScrollTo().assertIsDisplayed()
        compose.onNodeWithTag("arm-workspace-option-/srv/other").assertIsDisplayed()

        compose.onNodeWithTag("arm-workspace-option-/srv/whelk").assertIsSelected()
        compose.onNodeWithTag("arm-workspace-option-/srv/other").assertIsNotSelected()

        compose.onNodeWithTag("arm-workspace-option-/srv/other").performScrollTo().performClick()

        compose.onNodeWithTag("arm-workspace-option-/srv/other").assertIsSelected()
        compose.onNodeWithTag("arm-workspace-option-/srv/whelk").assertIsNotSelected()
    }
}
