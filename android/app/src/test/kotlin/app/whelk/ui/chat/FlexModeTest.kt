package app.whelk.ui.chat

import androidx.window.layout.FoldingFeature
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class FlexModeTest {
    private fun cases(): List<JsonObject> {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/flex/cases.json")
        return Json.parseToJsonElement(file.readText()).jsonArray.map { it.jsonObject }
    }

    @Test
    fun everySharedFoldCaseGivesTheSameComposerHeight() {
        val all = cases()
        assertEquals("the shared Flex Mode fixture changed; update both suites", 10, all.size)
        for (case in all) {
            val chat = case.getValue("chat").jsonObject
            val top = chat.getValue("top").jsonPrimitive.int
            val bounds =
                ChatBounds(
                    top = top,
                    bottom = top + chat.getValue("height").jsonPrimitive.int,
                    width = chat.getValue("width").jsonPrimitive.int,
                )
            val foldJson = case["fold"]
            val fold =
                if (foldJson == null || foldJson is JsonNull) {
                    null
                } else {
                    val f = foldJson.jsonObject
                    val x = f.getValue("x").jsonPrimitive.int
                    val y = f.getValue("y").jsonPrimitive.int
                    FoldBounds(
                        left = x,
                        top = y,
                        right = x + f.getValue("width").jsonPrimitive.int,
                        bottom = y + f.getValue("height").jsonPrimitive.int,
                    )
                }
            val expected = case["expected"]?.takeIf { it !is JsonNull }?.jsonPrimitive?.int
            val name = case.getValue("name").jsonPrimitive.content
            assertEquals(name, expected, FlexMode.composerHeight(bounds, fold, minimumHalf = 120))
        }
    }

    @Test
    fun onlyAHalfOpenedHorizontalFoldIsATabletop() {
        assertTrue(FlexMode.isTabletop(FoldingFeature.State.HALF_OPENED, FoldingFeature.Orientation.HORIZONTAL))
        assertFalse(FlexMode.isTabletop(FoldingFeature.State.FLAT, FoldingFeature.Orientation.HORIZONTAL))
        assertFalse(FlexMode.isTabletop(FoldingFeature.State.HALF_OPENED, FoldingFeature.Orientation.VERTICAL))
    }
}
