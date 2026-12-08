import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Transcript readers")
@MainActor
struct TranscriptReaderTests {

  private func settle() async {
    for _ in 0..<50 {
      await Task.yield()
      try? await Task.sleep(for: .milliseconds(10))
    }
  }

  @Test("reading a second conversation leaves the first live")
  func readingASecondConversationLeavesTheFirstLive() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let first = try environment.conversations.createConversation(title: "Main window")
    let second = try environment.conversations.createConversation(title: "Quick chat")

    environment.readTranscript(of: first.id)
    environment.readTranscript(of: second.id)

    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-first"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-first"), text: "in the main window")),
        .messageEnd(MessageEnd(messageID: MessageID("m-first"), stopReason: .natural)),
      ], to: first.id)
    await settle()

    #expect(
      environment.transcript(for: first.id).messages.first?.text == "in the main window",
      "the first conversation must still be read after a second one is opened"
    )
    #expect(
      environment.transcript(for: second.id).messages.isEmpty,
      "and its message must not appear in the other one"
    )
  }

  @Test("the second conversation is read too")
  func theSecondConversationIsReadToo() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let first = try environment.conversations.createConversation(title: "Main window")
    let second = try environment.conversations.createConversation(title: "Quick chat")

    environment.readTranscript(of: first.id)
    environment.readTranscript(of: second.id)

    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-second"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-second"), text: "in the quick chat")),
        .messageEnd(MessageEnd(messageID: MessageID("m-second"), stopReason: .natural)),
      ], to: second.id)
    await settle()

    #expect(environment.transcript(for: second.id).messages.first?.text == "in the quick chat")
    #expect(environment.transcript(for: first.id).messages.isEmpty)
  }

  @Test("the first message in a fresh conversation reaches its reader")
  func theFirstMessageReachesItsReader() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Fresh")

    environment.readTranscript(of: conversation.id)
    #expect(environment.transcript(for: conversation.id).messages.isEmpty)

    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-1"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-1"), text: "the first thing said")),
        .messageEnd(MessageEnd(messageID: MessageID("m-1"), stopReason: .natural)),
      ], to: conversation.id)
    await settle()

    #expect(
      environment.transcript(for: conversation.id).messages.first?.text == "the first thing said",
      "an observer that started before the first write must still hear about it"
    )
  }

  @Test("reading a conversation twice is idempotent")
  func readingTwiceIsIdempotent() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Twice")

    environment.readTranscript(of: conversation.id)
    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-1"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-1"), text: "said once")),
        .messageEnd(MessageEnd(messageID: MessageID("m-1"), stopReason: .natural)),
      ], to: conversation.id)
    await settle()

    environment.readTranscript(of: conversation.id)
    #expect(
      environment.transcript(for: conversation.id).messages.first?.text == "said once",
      "asking again must not drop what the reader already delivered"
    )
  }

  @Test("the oldest reader is evicted, and the newest is not")
  func theOldestReaderIsEvicted() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    var conversations: [ConversationRecord] = []
    for index in 0...4 {
      conversations.append(try environment.conversations.createConversation(title: "\(index)"))
    }

    for conversation in conversations {
      environment.readTranscript(of: conversation.id)
    }
    await settle()

    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-old"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-old"), text: "into the evicted one")),
        .messageEnd(MessageEnd(messageID: MessageID("m-old"), stopReason: .natural)),
      ], to: conversations[0].id)
    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-new"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-new"), text: "into the newest one")),
        .messageEnd(MessageEnd(messageID: MessageID("m-new"), stopReason: .natural)),
      ], to: conversations[4].id)
    await settle()

    #expect(
      environment.transcript(for: conversations[0].id).messages.isEmpty,
      "the reader nobody asked for in the longest time is the one that goes"
    )
    #expect(
      environment.transcript(for: conversations[4].id).messages.first?.text
        == "into the newest one",
      "and the one most recently asked for must still be read"
    )
  }

  @Test("stopping forgets what it held")
  func stoppingForgetsWhatItHeld() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Gone")

    environment.readTranscript(of: conversation.id)
    try environment.conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m-1"), role: .user)),
        .messageDelta(MessageDelta(messageID: MessageID("m-1"), text: "said")),
        .messageEnd(MessageEnd(messageID: MessageID("m-1"), stopReason: .natural)),
      ], to: conversation.id)
    await settle()
    #expect(!environment.transcript(for: conversation.id).messages.isEmpty)

    environment.stopReading(conversation.id)
    #expect(environment.transcript(for: conversation.id).messages.isEmpty)

    environment.readTranscript(of: conversation.id)
    await settle()
    #expect(
      environment.transcript(for: conversation.id).messages.first?.text == "said",
      "reopening a conversation has to read it again"
    )
  }
}
