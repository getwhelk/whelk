package app.whelk

import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.SearchResults
import app.whelk.ui.AdaptiveWidth
import app.whelk.ui.ConversationListScreen
import app.whelk.ui.ConversationPanes
import app.whelk.ui.TAG_DETAIL_PANE
import app.whelk.ui.TAG_LIST_PANE
import app.whelk.ui.TAG_PANE_DIVIDER
import app.whelk.ui.isExpandedWidth
import app.whelk.ui.theme.WhelkTheme
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.SessionPanes
import uniffi.whelk_core.sessionPanesForget
import uniffi.whelk_core.sessionPanesOpenBeside
import uniffi.whelk_core.sessionPanesSelect

class ConversationPanesTest {
    @get:Rule val compose = createComposeRule()

    private val tablet = DpSize(1280.dp, 800.dp)
    private val phone = DpSize(411.dp, 891.dp)

    private fun panes(
        size: DpSize,
        initial: String? = null,
    ) {
        compose.setContent {
            var panes by remember { mutableStateOf(SessionPanes(initial, null, null, 0.5)) }
            var conversations by remember {
                mutableStateOf(
                    listOf(
                        Conversation(id = "plan", title = "Plan the week"),
                        Conversation(id = "build", title = "Fix the build"),
                    ),
                )
            }
            WhelkTheme {
                DeviceConfigurationOverride(DeviceConfigurationOverride.ForcedSize(size)) {
                    AdaptiveWidth { expanded ->
                        ConversationPanes(
                            expanded = expanded,
                            panes = panes,
                            onPanes = { panes = it },
                            list = { modifier ->
                                ConversationListScreen(
                                    modifier = modifier,
                                    selectedId = panes.primary,
                                    sidebar = expanded,
                                    conversations = conversations,
                                    onOpen = { panes = sessionPanesSelect(panes, it.id) },
                                    onOpenBeside =
                                        if (expanded) {
                                            { panes = sessionPanesOpenBeside(panes, it.id, null) }
                                        } else {
                                            null
                                        },
                                    onNewChat = {},
                                    onSettings = {},
                                    onProjects = {},
                                    onHubSessions = {},
                                    onArtifacts = {},
                                    onTogglePin = {},
                                    onDelete = { gone ->
                                        panes = sessionPanesForget(panes, gone.id)
                                        conversations = conversations - gone
                                    },
                                    onRename = { _, _ -> },
                                    onSearch = { SearchResults() },
                                )
                            },
                            detail = { id, _ -> Text("Transcript of $id", Modifier.testTag("transcript")) },
                        )
                    }
                }
            }
        }
    }

    private fun row(title: String) =
        compose.onNode(
            SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected) and
                hasText(title) and
                hasAnyAncestor(hasTestTag(TAG_LIST_PANE)),
        )

    @Test
    fun theExpandedBreakpointIsTheWindowManagerOne() {
        assertFalse(isExpandedWidth(411f, 891f))
        assertFalse(isExpandedWidth(839f, 1000f))
        assertTrue(isExpandedWidth(840f, 600f))
        assertTrue(isExpandedWidth(1280f, 800f))
    }

    @Test
    fun aTabletStartsWithTheListBesideAnEmptyDetail() {
        panes(tablet)

        compose.onNodeWithTag(TAG_LIST_PANE).assertIsDisplayed()
        compose.onNodeWithTag(TAG_DETAIL_PANE).assertIsDisplayed()
        compose.onNodeWithText("No conversation selected.").assertIsDisplayed()
        row("Plan the week").assertIsNotSelected()
        row("Fix the build").assertIsNotSelected()
    }

    @Test
    fun aTabletOpensTheConversationBesideTheList() {
        panes(tablet)

        row("Fix the build").performClick()
        compose.onNodeWithTag(TAG_LIST_PANE).assertIsDisplayed()
        compose.onNodeWithText("Transcript of build").assertIsDisplayed()
        row("Fix the build").assertIsSelected()
        row("Plan the week").assertIsNotSelected()

        row("Plan the week").performClick()
        compose.onNodeWithText("Transcript of plan").assertIsDisplayed()
        row("Plan the week").assertIsSelected()
        row("Fix the build").assertIsNotSelected()
    }

    @Test
    fun deletingTheOpenConversationEmptiesTheDetail() {
        panes(tablet, initial = "build")
        compose.onNodeWithText("Transcript of build").assertIsDisplayed()

        row("Fix the build").performTouchInput { longClick() }
        compose.onNodeWithText("Delete").performClick()
        compose.onNodeWithText("Delete the conversation").performClick()

        compose.onNodeWithTag("transcript").assertDoesNotExist()
        compose.onNodeWithText("No conversation selected.").assertIsDisplayed()
        row("Plan the week").assertIsNotSelected()
    }

    @Test
    fun aTabletOpensASecondSessionBesideTheFirst() {
        panes(tablet, initial = "build")

        row("Plan the week").performTouchInput { longClick() }
        compose.onNodeWithText("Open beside").performClick()

        compose.onNodeWithText("Transcript of build").assertIsDisplayed()
        compose.onNodeWithText("Transcript of plan").assertIsDisplayed()
        compose.onNodeWithTag(TAG_PANE_DIVIDER).assertIsDisplayed()
        row("Fix the build").assertIsSelected()
    }

    @Test
    fun deletingTheSecondSessionClosesItsPane() {
        panes(tablet, initial = "build")
        row("Plan the week").performTouchInput { longClick() }
        compose.onNodeWithText("Open beside").performClick()

        row("Plan the week").performTouchInput { longClick() }
        compose.onNodeWithText("Delete").performClick()
        compose.onNodeWithText("Delete the conversation").performClick()

        compose.onNodeWithTag(TAG_PANE_DIVIDER).assertDoesNotExist()
        compose.onNodeWithText("Transcript of build").assertIsDisplayed()
    }

    @Test
    fun aPhoneOffersNoSecondSession() {
        panes(phone)

        compose.onNodeWithText("Fix the build").performTouchInput { longClick() }
        compose.onNodeWithText("Rename").assertIsDisplayed()
        compose.onNodeWithText("Open beside").assertDoesNotExist()
    }

    @Test
    fun aPhoneShowsOnlyTheList() {
        panes(phone, initial = "build")

        compose.onNodeWithTag(TAG_LIST_PANE).assertIsDisplayed()
        compose.onNodeWithTag(TAG_DETAIL_PANE).assertDoesNotExist()
        compose.onNodeWithTag("transcript").assertDoesNotExist()
        compose.onNodeWithText("Fix the build").assertIsDisplayed()
        row("Fix the build").assertDoesNotExist()
    }
}
