package app.whelk

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.security.warning
import app.whelk.ui.components.SERVER_EXPOSURE_WARNING_TAG
import app.whelk.ui.components.ServerExposureNotice
import app.whelk.ui.theme.WhelkTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.ServerExposure

class ServerExposureNoticeTest {
    @get:Rule
    val compose = createComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun render(url: String) {
        compose.setContent { WhelkTheme { ServerExposureNotice(url) } }
    }

    @Test
    fun anExposedAddressDrawsItsSentence() {
        render("http://agent.example.com:4096")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertIsDisplayed()
        compose
            .onNodeWithText(ServerExposure.EXPOSED.warning(context)!!)
            .assertIsDisplayed()
    }

    @Test
    fun aTunneledAddressDrawsItsSentence() {
        render("https://brave-pine-tiger.trycloudflare.com/v1")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertIsDisplayed()
    }

    @Test
    fun anOrdinaryAddressDrawsNothing() {
        render("http://192.168.1.50:1234")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertDoesNotExist()
    }

    @Test
    fun httpsDrawsNothing() {
        render("https://mac-studio.local:4096")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertDoesNotExist()
    }

    @Test
    fun anEmptyAddressDrawsNothing() {
        render("")
        compose.onNodeWithTag(SERVER_EXPOSURE_WARNING_TAG).assertDoesNotExist()
    }

    @Test
    fun theNoticeIsOneNodeForAScreenReader() {
        render("http://agent.example.com:4096")
        val sentence = ServerExposure.EXPOSED.warning(context)!!
        assertEquals(
            1,
            compose.onAllNodesWithText(sentence).fetchSemanticsNodes().size,
        )
    }
}
