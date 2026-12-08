package app.whelk.core.event

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.StageState
import uniffi.whelk_core.changeRows
import uniffi.whelk_core.decodeChangeSet
import uniffi.whelk_core.decodeRefs
import uniffi.whelk_core.filterRefs
import uniffi.whelk_core.splitHunks
import java.io.File

class ChangeSetParityTest {
    private val fixture by lazy {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/change-set.json")
        assertTrue("shared change set fixture not found at ${file.absolutePath}", file.exists())
        Json.parseToJsonElement(file.readText()).jsonObject
    }

    private fun wire(stage: StageState) =
        when (stage) {
            StageState.STAGED -> "staged"
            StageState.UNSTAGED -> "unstaged"
            StageState.PARTIAL -> "partial"
        }

    @Test
    fun theChangeSetFoldsToTheSharedRows() {
        val set = decodeChangeSet(fixture["change_set"].toString())!!
        assertEquals("feature/changes", set.branch)
        assertEquals("owner/name", set.repo)
        val rows =
            changeRows(set.files).map { row ->
                buildJsonObject {
                    put("path", row.path)
                    put("name", row.name)
                    put("depth", JsonPrimitive(row.depth.toLong()))
                    put("folder", row.folder)
                    put("status", row.status)
                    put("stage", wire(row.stage))
                }
            }
        assertEquals(10, rows.size)
        assertEquals(fixture["rows"], JsonArray(rows))
    }

    @Test
    fun thePatchSplitsIntoTheSharedHunks() {
        val hunksFixture = fixture["hunks"]!!.jsonObject
        val patch = hunksFixture["patch"]!!.jsonPrimitive.content
        val split = hunksFixture["split"]!!.jsonArray
        val hunks = splitHunks(patch)
        assertEquals(split.size, hunks.size)
        hunks.forEachIndexed { i, hunk ->
            val want = split[i].jsonObject
            assertEquals(want["index"]!!.jsonPrimitive.int.toUInt(), hunk.index)
            assertEquals(want["header"]!!.jsonPrimitive.content, hunk.header)
            assertEquals(want["additions"]!!.jsonPrimitive.int.toUInt(), hunk.additions)
            assertEquals(want["deletions"]!!.jsonPrimitive.int.toUInt(), hunk.deletions)
            assertTrue(hunk.patch.startsWith("diff --git a/src/a.rs"))
            assertTrue(hunk.patch.contains(hunk.header))
        }
    }

    @Test
    fun theRefsListingDecodesAndFilters() {
        val refsFixture = fixture["refs"]!!.jsonObject
        val refs = decodeRefs(refsFixture["listing"].toString())!!
        assertEquals(3, refs.size)
        assertEquals("feature/changes", refs.first { it.current }.name)
        for (key in listOf("filter", "filter_path")) {
            val spec = refsFixture[key]!!.jsonObject
            val query = spec["query"]!!.jsonPrimitive.content
            val want = spec["names"]!!.jsonArray.map { it.jsonPrimitive.content }
            assertEquals(want, filterRefs(refs, query).map { it.name })
        }
    }
}
