package app.whelk.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.PatchLineKind
import uniffi.whelk_core.classifyPatch
import uniffi.whelk_core.looksLikeDiff
import uniffi.whelk_core.parseUnifiedDiff

class DiffFfiTest {
    @Test
    fun hunkBodyLinesThatLookLikeMarkersAreCountedNotMisread() {
        val raw =
            "diff --git a/doc.md b/doc.md\n" +
                "--- a/doc.md\n" +
                "+++ b/doc.md\n" +
                "@@ -1,2 +1,3 @@\n" +
                "+++ this is content, not a marker\n" +
                "--- this is also content\n" +
                " context\n"
        val files = parseUnifiedDiff(raw)
        assertEquals(1, files.size)
        assertEquals("doc.md", files[0].file)
        assertEquals(1u, files[0].additions)
        assertEquals(1u, files[0].deletions)
    }

    @Test
    fun aDeletedFileFallsBackToTheOldSide() {
        val raw =
            "diff --git a/gone.txt b/gone.txt\n" +
                "deleted file mode 100644\n" +
                "--- a/gone.txt\n" +
                "+++ /dev/null\n" +
                "@@ -1,2 +0,0 @@\n" +
                "-one\n" +
                "-two\n"
        val files = parseUnifiedDiff(raw)
        assertEquals("gone.txt", files[0].file)
        assertEquals("deleted", files[0].status)
    }

    @Test
    fun gitStyleKeepsPreHunkLinesAsHeaders() {
        val lines =
            classifyPatch(
                "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n-old\n+new",
            )
        assertEquals(PatchLineKind.HEADER, lines[1].kind)
        assertEquals(PatchLineKind.HEADER, lines[2].kind)
        assertEquals(PatchLineKind.DELETION, lines[4].kind)
        assertEquals(PatchLineKind.ADDITION, lines[5].kind)
    }

    @Test
    fun aHeaderlessPatchColorsByPrefix() {
        val lines = classifyPatch("  context\n+ added\n- removed")
        assertEquals(PatchLineKind.CONTEXT, lines[0].kind)
        assertEquals(PatchLineKind.ADDITION, lines[1].kind)
        assertEquals(PatchLineKind.DELETION, lines[2].kind)
    }

    @Test
    fun aJoinedPathListIsNotADiff() {
        assertFalse(looksLikeDiff("src/a.rs, src/b.rs"))
        assertTrue(looksLikeDiff("@@ -1 +1 @@"))
        assertTrue(looksLikeDiff("+ added\n- removed"))
    }
}
