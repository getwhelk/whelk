import Testing

@testable import Whelk
@testable import WhelkKit

struct ToolResultLayoutTests {
  @Test("an edit's diff shows open, and other parts fold under Output")
  func diffsShowOpen() {
    let diff = ToolResultPart.diff(path: "f.txt", diff: "@@ -1 +1 @@\n-a\n+b")
    let text = ToolResultPart.text("Edited f.txt.")
    let layout = ToolResultLayout(parts: [text, diff])
    #expect(layout.open == [diff])
    #expect(layout.folded == [text])
  }

  @Test("each diff line takes its brand role from the core classifier")
  func diffLineRoles() {
    let kinds = PatchText.classify("@@ -1 +1 @@\n-removed\n+added\n kept").map(\.kind)
    #expect(kinds == [.header, .deletion, .addition, .context])
  }

  @Test("an added line and a removed line take different colors")
  func addedAndRemovedDiffer() {
    for palette in DiffPalette.choices {
      #expect(palette.added != palette.removed)
    }
  }

  @Test("an image part carries its media type and base64 data")
  func imagePartCarriesMediaTypeAndData() {
    let image = ToolResultPart.image(mediaType: "image/png", data: "aGVsbG8=")
    #expect(image.isImage)
    #expect(!image.isDiff)
    guard case .image(let mediaType, let data) = image else {
      Issue.record("expected an image part")
      return
    }
    #expect(mediaType == "image/png")
    #expect(data == "aGVsbG8=")
  }

  @Test("an image part folds under Output, and a diff stays open")
  func imageFoldsUnderOutput() {
    let image = ToolResultPart.image(mediaType: "image/png", data: "aGVsbG8=")
    let diff = ToolResultPart.diff(path: "f.txt", diff: "@@ -1 +1 @@\n-a\n+b")
    let layout = ToolResultLayout(parts: [image, diff])
    #expect(layout.open == [diff])
    #expect(layout.folded == [image])
  }

  @Test("a running command shows the core's tail of its output")
  func liveOutputTailComesFromTheCore() {
    let output = (1...20).map { "line \($0)\n" }.joined()
    let shown = liveOutputTail(output: output, maxLines: liveOutputShownLines())
    #expect(shown.split(separator: "\n").count == 12)
    #expect(shown.hasSuffix("line 20"))
  }
}
