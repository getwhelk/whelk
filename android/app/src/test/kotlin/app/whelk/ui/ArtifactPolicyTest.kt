package app.whelk.ui

import org.junit.Assert.assertTrue
import org.junit.Test

class ArtifactPolicyTest {
    @Test
    fun `the policy refuses connections and names no host`() {
        assertTrue(ARTIFACT_POLICY_TEXT.contains("default-src 'none'"))
        assertTrue(ARTIFACT_POLICY_TEXT.contains("connect-src 'none'"))
        val directives = ARTIFACT_POLICY_TEXT.substringAfter("content=\"").substringBefore("\"")
        assertTrue(!directives.contains("http://"))
        assertTrue(!directives.contains("https://"))
        assertTrue(!directives.contains("*"))
    }

    @Test
    fun `a document with no doctype takes the policy first`() {
        val out = withArtifactPolicy("<p>hello</p>")
        assertTrue(out.startsWith("<meta http-equiv=\"Content-Security-Policy\""))
        assertTrue(out.endsWith("<p>hello</p>"))
    }

    @Test
    fun `a doctype stays first, so the document is not in quirks mode`() {
        val out = withArtifactPolicy("<!DOCTYPE html><html><body>hi</body></html>")
        assertTrue(out.startsWith("<!DOCTYPE html><meta http-equiv="))
        assertTrue(out.indexOf("Content-Security-Policy") < out.indexOf("<html>"))
    }

    @Test
    fun `a lower-case doctype behind whitespace is still a doctype`() {
        val out = withArtifactPolicy("\n  <!doctype html>\n<p>hi</p>")
        assertTrue(out.startsWith("\n  <!doctype html><meta http-equiv="))
    }

    @Test
    fun `an unterminated doctype takes the policy first rather than a guess`() {
        val out = withArtifactPolicy("<!doctype html")
        assertTrue(out.startsWith("<meta http-equiv="))
    }

    @Test
    fun `an empty document still carries the policy`() {
        assertTrue(withArtifactPolicy("").startsWith("<meta http-equiv="))
        assertTrue(withArtifactPolicy("   ").startsWith("<meta http-equiv="))
    }

    @Test
    fun `a doctype in the body is not the document's doctype`() {
        val out = withArtifactPolicy("<p>&lt;!doctype html&gt;</p>")
        assertTrue(out.startsWith("<meta http-equiv="))
    }

    private companion object {
        val ARTIFACT_POLICY_TEXT = withArtifactPolicy("")
    }
}
