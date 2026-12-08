import Foundation
import SwiftUI
import Testing

@testable import Whelk

@Suite("Drag and drop into the composer")
@MainActor
struct ComposerDropTests {
  @Test("a dropped file stays an attachment, and a web link or text goes into the composer")
  func dropsAreSortedByKind() {
    let file = URL(fileURLWithPath: "/tmp/notes.md")
    let web = URL(string: "https://getwhelk.com/docs")!
    let sorted = composerDrops([
      .url(file), .url(web), .text("Review WHK-1430"), .text("   "),
    ])

    #expect(sorted.attachments == [file])
    #expect(sorted.text == ["https://getwhelk.com/docs", "Review WHK-1430"])
  }

  @Test("a file URL that arrives as text is still an attachment")
  func fileURLTextIsAnAttachment() {
    let sorted = composerDrops([.text("file:///tmp/a.png")])

    #expect(sorted.attachments == [URL(string: "file:///tmp/a.png")!])
    #expect(sorted.text.isEmpty)
  }

  @Test("dropped text goes in at the caret and does not touch the rest of the draft")
  func dropInsertsAtTheCaret() {
    let draft = ComposerDraft()
    draft.text = "read this"
    draft.selection = TextSelection(
      insertionPoint: draft.text.index(draft.text.startIndex, offsetBy: 4))

    draft.insertDropped("https://a.b")

    #expect(draft.text == "read https://a.b this")
    guard case .selection(let range) = draft.selection?.indices else {
      Issue.record("the caret was not placed")
      return
    }
    #expect(draft.text[..<range.lowerBound] == "read https://a.b")
  }

  @Test("with no caret the dropped text is appended")
  func dropWithNoCaretAppends() {
    let draft = ComposerDraft()
    draft.text = "see"

    draft.insertDropped("café")

    #expect(draft.text == "see café")
  }

  @Test("a lone web address drags as a link, and prose drags as text only")
  func draggedLinkOnlyForALoneAddress() {
    #expect(DraggedText(text: "https://getwhelk.com").link == "https://getwhelk.com")
    #expect(DraggedText(text: "see https://getwhelk.com").link == nil)
  }
}
