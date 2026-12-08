import Foundation
import SwiftUI
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Composer draft survival")
@MainActor
struct ComposerDraftTests {

  private static let attachment = MessageAttachment(
    id: "att-1", kind: .text, mimeType: "text/plain", filename: "note.txt",
    data: Data("hi".utf8))

  @Test("the same conversation keeps one draft across fetches")
  func sameConversationKeepsOneDraft() async {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let id = ConversationID("c-1")

    let first = environment.composerDraft(for: id)
    let second = environment.composerDraft(for: id)

    #expect(first === second)
  }

  @Test("each conversation gets its own draft")
  func eachConversationGetsItsOwnDraft() async {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()

    let one = environment.composerDraft(for: ConversationID("c-1"))
    let two = environment.composerDraft(for: ConversationID("c-2"))

    #expect(one !== two)
  }

  @Test("a hoisted draft survives a ChatView teardown")
  func hoistedDraftSurvivesTeardown() async {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let id = ConversationID("c-1")

    let composer = environment.composerDraft(for: id)
    composer.text = "half a thought"
    composer.selection = TextSelection(insertionPoint: "half a thought".startIndex)
    composer.attachments = [Self.attachment]
    composer.isAtEnd = false

    let afterRebuild = environment.composerDraft(for: id)

    #expect(afterRebuild === composer)
    #expect(afterRebuild.text == "half a thought")
    #expect(afterRebuild.selection != nil)
    #expect(afterRebuild.attachments == [Self.attachment])
    #expect(afterRebuild.isAtEnd == false)
  }

  @Test("clearing a draft resets the transient fields on send")
  func clearingResetsTransientFields() {
    let composer = ComposerDraft()
    composer.text = "to send"
    composer.selection = TextSelection(insertionPoint: "to send".startIndex)
    composer.attachments = [Self.attachment]

    composer.clear()

    #expect(composer.text.isEmpty)
    #expect(composer.selection == nil)
    #expect(composer.attachments.isEmpty)
  }
}
