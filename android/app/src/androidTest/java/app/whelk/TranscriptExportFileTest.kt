package app.whelk

import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.export.TranscriptExportFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TranscriptExportFileTest {
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun theExportIsReadableThroughTheProvider() {
        val markdown = "# Shells\n\n**You:**\n\nWhat's a whelk?\n"
        val uri = TranscriptExportFile.write(context, "Shells", markdown, "md")

        assertEquals("content", uri.scheme)
        val read =
            context.contentResolver.openInputStream(uri).use { stream ->
                requireNotNull(stream).readBytes().decodeToString()
            }
        assertEquals(markdown, read)
    }

    @Test
    fun aTranscriptLargerThanTheBinderBufferStillShares() {
        val markdown = "# Long\n" + "a reply with some code in it\n".repeat(80_000)
        assertTrue("the fixture must exceed 1 MB", markdown.length > 1_000_000)

        val uri = TranscriptExportFile.write(context, "Long", markdown, "md")
        val read =
            context.contentResolver.openInputStream(uri).use { stream ->
                requireNotNull(stream).readBytes().decodeToString()
            }
        assertEquals(markdown.length, read.length)
    }

    @Test
    fun aTitleWithPathSeparatorsStaysInsideTheExportDirectory() {
        val uri = TranscriptExportFile.write(context, "../../etc/passwd", "# x\n", "md")
        assertEquals("content", uri.scheme)
        assertTrue(
            "the file must sit under the exports path: $uri",
            uri.path.orEmpty().startsWith("/exports/"),
        )
        context.contentResolver.openInputStream(uri).use { requireNotNull(it) }
    }

    @Test
    fun onlyTheMostRecentExportIsLeftBehind() {
        val first = TranscriptExportFile.write(context, "First conversation", "# First\n", "md")
        val second = TranscriptExportFile.write(context, "Second conversation", "# Second\n", "md")

        context.contentResolver.openInputStream(second).use { requireNotNull(it) }

        val exports =
            java.io
                .File(context.cacheDir, "exports")
                .listFiles()
                .orEmpty()
        assertEquals(
            "an earlier export was left in cache: ${exports.map { it.name }}",
            1,
            exports.size,
        )
        assertTrue(exports.single().name.startsWith("Second"))
        assertTrue("the first URI should no longer resolve", first != second)
    }

    @Test
    fun clearingRemovesEveryExport() {
        TranscriptExportFile.write(context, "First conversation", "# First\n", "md")

        TranscriptExportFile.clear(context)

        val exports =
            java.io
                .File(context.cacheDir, "exports")
                .listFiles()
                .orEmpty()
        assertEquals(
            "a plaintext export survived clearing: ${exports.map { it.name }}",
            0,
            exports.size,
        )
    }

    @Test
    fun clearingAnEmptyCacheIsFine() {
        TranscriptExportFile.clear(context)
        TranscriptExportFile.clear(context)
    }

    @Test
    fun aTitleWithNothingUsableStillProducesAFile() {
        val uri = TranscriptExportFile.write(context, "///", "# x\n", "md")
        assertTrue(uri.path.orEmpty().endsWith("/conversation.md"))
    }

    @Test
    fun aJSONExportTakesTheJSONExtension() {
        val uri = TranscriptExportFile.write(context, "Shells", "{\"title\":\"Shells\"}", "json")
        assertTrue(uri.path.orEmpty().endsWith("/Shells.json"))
    }
}
