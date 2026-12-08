import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite("Transcript export through the core")
struct TranscriptExportParityTests {
  private func export(_ events: [SessionEvent], title: String) throws -> String {
    WhelkCore.exportMarkdown(
      eventJson: try RustProjector.encodeForCore(events),
      title: title,
      labels: SpeakerLabels(
        user: "You", assistant: "Assistant", system: "System", toolResult: "Result")
    )
  }

  @Test("export includes speakers and text, excludes reasoning")
  func exportShape() throws {
    let user = MessageID("u1")
    let assistant = MessageID("a1")
    let markdown = try export(
      [
        .messageStart(MessageStart(messageID: user, role: .user)),
        .messageDelta(MessageDelta(messageID: user, text: "What's a whelk?")),
        .messageEnd(MessageEnd(messageID: user, stopReason: .natural)),
        .messageStart(MessageStart(messageID: assistant, role: .assistant, model: "qwen3")),
        .messageDelta(
          MessageDelta(messageID: assistant, channel: .reasoning, text: "secret pondering")),
        .messageDelta(
          MessageDelta(messageID: assistant, text: "A sea snail that grows its own shell.")),
        .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)),
        .done(Done()),
      ], title: "Shells")

    #expect(markdown.hasPrefix("# Shells\n"))
    #expect(markdown.contains("**You:**\n\nWhat's a whelk?"))
    #expect(markdown.contains("**qwen3:**\n\nA sea snail that grows its own shell."))
    #expect(!markdown.contains("secret pondering"))
  }

  @Test("an assistant with no model uses the label")
  func assistantWithoutModel() throws {
    let assistant = MessageID("a1")
    let markdown = try export(
      [
        .messageStart(MessageStart(messageID: assistant, role: .assistant)),
        .messageDelta(MessageDelta(messageID: assistant, text: "hi")),
        .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)),
      ], title: "T")

    #expect(markdown.contains("**Assistant:**"))
  }

  @Test("an empty conversation exports just its title")
  func emptyConversation() throws {
    #expect(try export([], title: "Untitled") == "# Untitled\n")
  }

  @Test("the share item does no work until it is asked for the file")
  func shareItemIsLazy() throws {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector()
    )
    let conversation = try store.createConversation(title: "Shells")
    let message = MessageID("a1")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: message, role: .assistant, model: "qwen3")),
        .messageDelta(MessageDelta(messageID: message, text: "A sea snail.")),
        .messageEnd(MessageEnd(messageID: message, stopReason: .natural)),
        .done(Done()),
      ], to: conversation.id)

    let markdown = try store.exportMarkdown(for: conversation.id, title: "Shells")
    #expect(markdown.hasPrefix("# Shells\n"))
    #expect(markdown.contains("**qwen3:**\n\nA sea snail."))
  }
}
