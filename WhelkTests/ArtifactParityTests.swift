import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Artifacts folded out of the log")
struct ArtifactParityTests {
  private func reduce(_ records: [EventRecord]) throws -> [Artifact] {
    foldArtifacts(events: try RustProjector.logged(records), untitled: "Untitled artifact").map {
      Artifact(
        conversationID: ConversationID($0.conversationId), messageID: MessageID($0.messageId),
        index: Int($0.index), title: $0.title, html: $0.html,
        createdAt: Date(timeIntervalSince1970: Double($0.createdAtMs) / 1000))
    }
  }

  private let conversation = ConversationID("conv-1")

  private func turn(
    _ messageID: String,
    _ text: String,
    at seconds: TimeInterval,
    in conversationID: ConversationID? = nil,
    supersedes: String? = nil,
    ended: Bool = true
  ) -> [EventRecord] {
    let id = MessageID(messageID)
    let date = Date(timeIntervalSince1970: seconds)
    var events: [SessionEvent] = [
      .messageStart(
        MessageStart(
          messageID: id, role: .assistant, supersedes: supersedes.map { MessageID($0) }
        )),
      .messageDelta(MessageDelta(messageID: id, text: text)),
    ]
    if ended {
      events.append(.messageEnd(MessageEnd(messageID: id, stopReason: .natural)))
    }
    return events.enumerated().map { offset, event in
      EventRecord(
        conversationID: conversationID ?? conversation,
        seq: Int64(offset),
        timestamp: date,
        event: event
      )
    }
  }

  @Test("a fenced html block becomes an artifact, titled from the document")
  func findsArtifact() throws {
    let records = turn(
      "m1",
      """
      Here you go.

      ```html
      <title>Quarterly Report</title>
      <p>hello</p>
      ```
      """, at: 100)

    let artifacts = try reduce(records)
    #expect(artifacts.count == 1)
    #expect(artifacts.first?.title == "Quarterly Report")
    #expect(artifacts.first?.html.contains("```") == false)
    #expect(artifacts.first?.html.contains("<p>hello</p>") == true)
    #expect(artifacts.first?.conversationID == conversation)
  }

  @Test("a turn with two artifacts yields two distinguishable entries")
  func twoArtifactsInOneTurn() throws {
    let records = turn(
      "m1",
      """
      ```html
      <h1>First</h1>
      ```
      and

      ```html
      <h1>Second</h1>
      ```
      """, at: 100)

    let artifacts = try reduce(records)
    #expect(artifacts.map(\.title) == ["First", "Second"])
    #expect(Set(artifacts.map(\.id)).count == 2)
  }

  @Test("non-html fences are not artifacts, including html quoted inside one")
  func ignoresOtherLanguages() throws {
    let records = turn(
      "m1",
      """
      ```swift
      let x = 1
      ```

      ````markdown
      Here is how you write one:

      ```html
      <h1>Example</h1>
      ```
      ````
      """, at: 100)

    #expect(try reduce(records).isEmpty)
  }

  @Test("an unclosed fence is not an artifact")
  func ignoresUnclosedFence() throws {
    let records = turn(
      "m1",
      """
      ```html
      <h1>Truncated
      """, at: 100)

    #expect(try reduce(records).isEmpty)
  }

  @Test("a streaming turn contributes nothing until it ends")
  func ignoresUnfinishedTurn() throws {
    let records = turn(
      "m1",
      """
      ```html
      <h1>Live</h1>
      ```
      """, at: 100, ended: false)

    #expect(try reduce(records).isEmpty)
  }

  @Test("a superseded turn's artifact disappears with it")
  func hidesSupersededTurn() throws {
    let first = turn("m1", "```html\n<h1>Old</h1>\n```", at: 100)
    let second = turn("m2", "```html\n<h1>New</h1>\n```", at: 200, supersedes: "m1")

    let artifacts = try reduce(first + second)
    #expect(artifacts.map(\.title) == ["New"])
  }

  @Test("artifacts come back newest first, across conversations")
  func sortsNewestFirst() throws {
    let older = turn("m1", "```html\n<h1>Older</h1>\n```", at: 100)
    let newer = turn("m2", "```html\n<h1>Newer</h1>\n```", at: 200, in: ConversationID("conv-2"))

    #expect(try reduce(older + newer).map(\.title) == ["Newer", "Older"])
  }

  @Test("reasoning is not output, so a fence inside it isn't an artifact")
  func ignoresReasoningChannel() throws {
    let id = MessageID("m1")
    let records = [
      SessionEvent.messageStart(MessageStart(messageID: id, role: .assistant)),
      .messageDelta(
        MessageDelta(
          messageID: id, channel: .reasoning, text: "```html\n<h1>Draft</h1>\n```"
        )),
      .messageEnd(MessageEnd(messageID: id, stopReason: .natural)),
    ].enumerated().map { offset, event in
      EventRecord(
        conversationID: conversation, seq: Int64(offset),
        timestamp: Date(timeIntervalSince1970: 100), event: event
      )
    }

    #expect(try reduce(records).isEmpty)
  }

  @Test("a title falls back through heading to the name this client passes in")
  func titleFallbacks() throws {
    func title(of html: String) throws -> String? {
      try reduce(turn("m1", "```html\n\(html)\n```", at: 1)).first?.title
    }
    #expect(try title(of: "<title>A</title><h1>B</h1>") == "A")
    #expect(try title(of: "<h1>B</h1>") == "B")
    #expect(try title(of: "<h1><span>C</span></h1>") == "C")
    #expect(try title(of: "<p>nothing</p>") == "Untitled artifact")
  }

  @Test("the artifact language rule is one rule")
  func languageRule() {
    #expect(artifactLanguage(language: "html"))
    #expect(artifactLanguage(language: "HTML"))
    #expect(artifactLanguage(language: " html "))
    #expect(!artifactLanguage(language: "htmlx"))
    #expect(!artifactLanguage(language: "swift"))
    #expect(!artifactLanguage(language: nil))
  }
}

@Suite("The gallery's refold trigger")
struct ArtifactObservationTests {

  @Test("only a finished turn moves the refold trigger")
  func countTracksFinishedTurns() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "c")
    let id = MessageID("m1")

    func count() async throws -> Int? {
      for try await finished in store.observeFinishedTurnCount() { return finished }
      return nil
    }

    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: id, role: .assistant)),
        .messageDelta(MessageDelta(messageID: id, text: "a")),
        .messageDelta(MessageDelta(messageID: id, text: "b")),
      ], to: conversation.id)
    #expect(try await count() == 0)

    try store.appendBatch(
      [.messageEnd(MessageEnd(messageID: id, stopReason: .natural))], to: conversation.id
    )
    #expect(try await count() == 1)
  }

  @Test("the queried tag is the one actually stored")
  func tagMatchesStorage() {
    #expect(
      SessionEvent.messageEnd(MessageEnd(messageID: MessageID("m"), stopReason: .natural))
        .typeTag == SessionEvent.messageEndTypeTag
    )
  }
}
