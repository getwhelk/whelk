import Testing
import WhelkCore

@testable import Whelk

@Suite struct PatchTextClassifyTests {

  private func kinds(_ patch: String) -> [PatchText.Kind] {
    PatchText.classify(patch).map(\.kind)
  }

  @Test("headerless hub diff colors + and - lines by prefix")
  func headerlessHubDiff() {
    let diff = "  unchanged\n- old line\n+ new line\n  …"
    #expect(kinds(diff) == [.context, .deletion, .addition, .context])
  }

  @Test("a brand-new file's all-additions diff is all green")
  func allAdditions() {
    let diff = "+ line one\n+ line two"
    #expect(kinds(diff) == [.addition, .addition])
  }

  @Test("git-style diff keeps pre-hunk file headers as headers, colors within the hunk")
  func gitStyleDiff() {
    let diff = "--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n context\n-old\n+new"
    let entries = PatchText.classify(diff)
    #expect(entries[0].kind == .header)
    #expect(entries[1].kind == .header)
    #expect(entries[2].kind == .header)
    #expect(entries[3].kind == .context)
    #expect(entries[4].kind == .deletion)
    #expect(entries[5].kind == .addition)
  }

  @Test("headerless diff whose content contains @@ still colors by prefix")
  func atAtInContentIsNotAHunkHeader() {
    let diff = "- foo @@ bar\n+ baz"
    #expect(kinds(diff) == [.deletion, .addition])
  }

  @Test("looksLikeDiff accepts a real diff but rejects OpenCode's joined paths")
  func looksLikeDiff() {
    #expect(PatchText.looksLikeDiff("  ctx\n- old\n+ new"))
    #expect(PatchText.looksLikeDiff("+ only additions"))
    #expect(PatchText.looksLikeDiff("@@ -1 +1 @@\n-a\n+b"))
    #expect(!PatchText.looksLikeDiff("src/foo.swift, src/bar.swift"))
    #expect(!PatchText.looksLikeDiff(""))
    #expect(!PatchText.looksLikeDiff("my-app/Sources/Main.swift"))
  }
}
