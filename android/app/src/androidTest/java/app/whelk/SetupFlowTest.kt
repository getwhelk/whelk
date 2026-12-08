package app.whelk

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.unit.dp
import app.whelk.ui.components.SERVER_EXPOSURE_WARNING_TAG
import app.whelk.ui.setup.OnDevicePresence
import app.whelk.ui.setup.SetupScreen
import app.whelk.ui.setup.SetupState
import app.whelk.ui.theme.WhelkTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.SetupHub

class SetupFlowTest {
    @get:Rule
    val compose = createComposeRule()

    private fun openTheAnswerStep(
        onDeviceAvailable: Boolean,
        tall: Boolean = false,
        onFinished: (SetupState) -> Unit = {},
    ) {
        val onDevice = if (onDeviceAvailable) OnDevicePresence.Ready else OnDevicePresence.Absent
        compose.setContent {
            WhelkTheme {
                if (tall) {
                    Box(Modifier.fillMaxWidth().height(2400.dp)) {
                        SetupScreen(onFinished = onFinished, onDevice = onDevice)
                    }
                } else {
                    SetupScreen(onFinished = onFinished, onDevice = onDevice)
                }
            }
        }
        compose.onNodeWithText("Your private AI").assertIsDisplayed()
        compose.onNodeWithText("Continue").performClick()
        compose.onNodeWithText("Choose how Whelk answers").assertIsDisplayed()
    }

    @Test
    fun theWelcomeStepShowsEverythingWithoutScrolling() {
        compose.setContent {
            WhelkTheme {
                Box(Modifier.fillMaxWidth().height(800.dp)) {
                    SetupScreen(onFinished = {}, onDevice = OnDevicePresence.Absent)
                }
            }
        }

        compose.onNodeWithText("Your private AI").assertIsDisplayed()

        val footer =
            compose.onNodeWithText(
                "Nothing leaves this device until you test a server you named",
                substring = true,
            )
        footer.assertIsDisplayed()
        val continueButton = compose.onNodeWithText("Continue")
        continueButton.assertIsDisplayed()

        assertTrue(
            "The last section sits above the Continue control, never behind it",
            footer.fetchSemanticsNode().boundsInRoot.bottom <=
                continueButton.fetchSemanticsNode().boundsInRoot.top,
        )
    }

    @Test
    fun theAnswerStepLeadsWithTheServer() {
        openTheAnswerStep(onDeviceAvailable = true, tall = true)

        fun y(tag: String) =
            compose
                .onNodeWithTag(tag)
                .fetchSemanticsNode()
                .positionInRoot.y

        val direct = y("setup-provider-direct-choice")
        val cloud = y("setup-cloud-key-choice")
        val frontDoor = y("setup-pair-button")

        assertTrue(
            "The one scan-or-paste front door leads the step; the other ways stay optional, below it",
            frontDoor < direct && frontDoor < cloud,
        )
    }

    @Test
    fun theOnDeviceModelIsAbsentWhenTheDeviceCannotServeOne() {
        openTheAnswerStep(onDeviceAvailable = false)

        compose.onNodeWithText("Use the model on this device").assertDoesNotExist()
        compose.onNodeWithTag("setup-provider-direct-choice").assertIsDisplayed()
        compose.onNodeWithTag("setup-cloud-key-choice").performScrollTo().assertIsDisplayed()
    }

    @Test
    fun continueWaitsForAnAnswer() {
        openTheAnswerStep(onDeviceAvailable = false)

        compose.onNodeWithText("Continue").assertIsNotEnabled()
        compose.onNodeWithTag("setup-provider-direct-choice").performScrollTo().performClick()
        compose.onNodeWithText("Continue").assertIsEnabled()
    }

    @Test
    fun continueNeedsNoAnswerWhenTheDeviceModelIsPreArmed() {
        openTheAnswerStep(onDeviceAvailable = true)

        // The device model is pre-armed, so the first chat needs zero taps.
        compose.onNodeWithText("Continue").assertIsEnabled()
    }

    @Test
    fun aModelServerAddressSaysWhatItCosts() {
        openTheAnswerStep(onDeviceAvailable = false)

        compose.onNodeWithText("Use a model server or provider directly").performScrollTo().performClick()

        val field =
            compose.onNode(
                hasSetTextAction() and hasAnyAncestor(hasContentDescription("Server address")),
            )
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertDoesNotExist()

        field.performScrollTo()
        field.performTextReplacement("http://mac-studio.local:41235")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertDoesNotExist()

        field.performScrollTo()
        field.performTextReplacement("http://agent.example.com:41235")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).performScrollTo().assertIsDisplayed()
    }

    @Test
    fun theCloudKeyPathAsksForAKeyAndSaysWherePromptsGo() {
        openTheAnswerStep(onDeviceAvailable = false)

        compose.onNodeWithTag("setup-cloud-key-choice").performScrollTo().performClick()

        compose.onNodeWithTag("setup-cloud-key-field").performScrollTo().assertIsDisplayed()
        compose
            .onNodeWithText("Whelk sends your prompts to Anthropic when you use this key.", substring = true)
            .performScrollTo()
            .assertIsDisplayed()

        compose.onNodeWithText("Continue").assertIsNotEnabled()
        compose.onNodeWithTag("setup-cloud-key-field").performTextReplacement("sk-ant-test-key")
        compose.onNodeWithText("Continue").assertIsEnabled()
    }

    @Test
    fun theReviewReadsBackTheAnswerAndNotesTheDefaults() {
        openTheAnswerStep(onDeviceAvailable = false)

        compose.onNodeWithTag("setup-cloud-key-choice").performScrollTo().performClick()
        compose.onNodeWithTag("setup-cloud-key-field").performTextReplacement("sk-ant-test-key")
        compose.onNodeWithText("Continue").performClick()

        compose.onNodeWithText("Start your first conversation").assertIsDisplayed()
        compose.onNodeWithText("Anthropic (Claude, cloud)").performScrollTo().assertIsDisplayed()
        compose
            .onNodeWithText("recommended defaults", substring = true)
            .performScrollTo()
            .assertIsDisplayed()
    }

    @Test
    fun finishingOnTheOnDeviceModelReportsIt() {
        var finished: SetupState? = null
        var finishedCount = 0
        openTheAnswerStep(onDeviceAvailable = true) {
            finished = it
            finishedCount += 1
        }

        // The device model is pre-armed and has nothing to review, so the
        // answer step finishes straight into the chat: no Continue, no review.
        compose.onNodeWithText("Open Whelk").performClick()

        assertEquals(1, finishedCount)
        assertEquals(SetupHub.ON_DEVICE, finished?.hub)
    }

    @Test
    fun theFirstRunCanAddAnAgentBackend() {
        var addedUrl: String? = null
        compose.setContent {
            WhelkTheme {
                Box(Modifier.fillMaxWidth().height(2400.dp)) {
                    SetupScreen(
                        onFinished = {},
                        onDevice = OnDevicePresence.Absent,
                        onAddAgent = { addedUrl = it },
                    )
                }
            }
        }
        compose.onNodeWithText("Your private AI").assertIsDisplayed()
        compose.onNodeWithText("Continue").performClick()
        compose.onNodeWithText("Choose how Whelk answers").assertIsDisplayed()

        compose.onNodeWithTag("setup-agent-url-add").assertDoesNotExist()
        compose.onNodeWithTag("setup-agent-disclosure").performScrollTo().performClick()

        val field = compose.onNodeWithTag("setup-agent-url-field")
        field.performScrollTo()
        field.performTextReplacement("http://mac-studio.local:4096")
        compose.onNodeWithTag("setup-agent-url-add").performScrollTo().performClick()

        assertEquals("http://mac-studio.local:4096", addedUrl)
    }
}
