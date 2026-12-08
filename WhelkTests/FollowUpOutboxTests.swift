import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Follow-ups sent while a turn streams")
@MainActor
struct FollowUpOutboxTests {
  private struct Refused: Error {}

  private func fixture() throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/outbox.json")
    return try #require(
      JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
  }

  private func lines(_ value: Any?) throws -> [String] {
    try (value as? [Any] ?? []).map {
      String(decoding: try JSONSerialization.data(withJSONObject: $0), as: UTF8.self)
    }
  }

  private func objects(_ lines: [String]) -> NSArray {
    lines.compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) } as NSArray
  }

  @Test("the core rule matches the shared outbox fixture")
  func sharedFixture() throws {
    let fixture = try fixture()
    let routes = fixture["routes"] as? [[String: Any]] ?? []
    let next = fixture["next"] as? [[String: Any]] ?? []
    let deliveries = fixture["deliveries"] as? [[String: Any]] ?? []
    let counts: [Int] = [routes.count, next.count, deliveries.count]
    #expect(counts == [4, 5, 4], "the shared outbox fixture changed; update all three suites")
    for route in routes {
      let answer = followUpRoute(
        turnRunning: route["turn_running"] as? Bool ?? false,
        followUpsWaiting: route["follow_ups_waiting"] as? Bool ?? false,
        steers: route["steers"] as? Bool ?? false)
      #expect("\(answer)" == route["route"] as? String, "\(route)")
    }
    for item in next {
      let entries = (item["entries"] as? [[String: Any]] ?? []).map { entry in
        OutboxEntry(
          id: entry["id"] as? String ?? "",
          followUp: entry["follow_up"] as? Bool ?? false,
          state: ["queued": .queued, "delivered": .delivered][entry["state"] as? String ?? ""]
            ?? .failed)
      }
      let answer = nextFollowUp(
        entries: entries, armed: item["armed"] as? Bool ?? false,
        turnIdle: item["turn_idle"] as? Bool ?? false, sending: item["sending"] as? Bool ?? false)
      #expect(answer == item["next"] as? String, "\(item)")
    }
    for delivery in deliveries {
      let appended = deliverFollowUps(
        recorded: try lines(delivery["recorded"]), incoming: try lines(delivery["incoming"]))
      #expect(objects(appended).isEqual(delivery["appended"]))
    }
  }

  @Test("a message sent during a stream shows as queued at once, then lands in order")
  func queuesThenDeliversInOrder() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Follow-ups")
    let first = try environment.queueFollowUp("first", in: conversation.id)
    try environment.queueFollowUp("second", in: conversation.id)

    var state = try await environment.currentTranscript(for: conversation.id)
    #expect(state.queuedPrompts.map(\.text) == ["first", "second"])
    #expect(state.queuedPrompts.allSatisfy { $0.state == .queued })
    #expect(
      environment.nextFollowUp(
        of: state, armed: false, turnIdle: false, conversation: conversation.id) == nil,
      "nothing goes while the turn still streams")

    let head = try #require(
      environment.nextFollowUp(
        of: state, armed: false, turnIdle: true, conversation: conversation.id))
    #expect(head == first)
    try environment.deliverFollowUp(head, in: conversation.id)
    state = try await environment.currentTranscript(for: conversation.id)
    #expect(state.messages.map(\.text) == ["first"])
    #expect(state.messages.first?.role == .user)
    #expect(state.queuedPrompts.map(\.text) == ["second"])
  }

  @Test("a failed send stays in place, holds the queue, and retries")
  func failedSendRetriesInPlace() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Armed")
    let id = try environment.queueFollowUp("check the build", in: conversation.id)
    try environment.queueFollowUp("then the tests", in: conversation.id)

    await environment.sendFollowUp(id, in: conversation.id) { _ in throw Refused() }
    var state = try await environment.currentTranscript(for: conversation.id)
    #expect(state.queuedPrompts.first?.state == .failed)
    #expect(
      environment.nextFollowUp(
        of: state, armed: true, turnIdle: true, conversation: conversation.id) == nil,
      "a failed head holds the ones behind it, so the order stays")

    var posted: [String] = []
    await environment.sendFollowUp(id, in: conversation.id) { posted.append($0) }
    state = try await environment.currentTranscript(for: conversation.id)
    #expect(posted == ["check the build"])
    #expect(state.queuedPrompts.first?.state == .delivered)

    let started = AppEnvironment.withFollowUps(
      [.promptDequeued(PromptDequeued(queueID: id, outcome: .sent))]
    ) { try environment.conversations.queueEvents(for: conversation.id) }
    try environment.conversations.appendBatch(started, to: conversation.id)
    state = try await environment.currentTranscript(for: conversation.id)
    #expect(state.messages.map(\.text) == ["check the build"])
    #expect(state.queuedPrompts.map(\.text) == ["then the tests"])
  }

  @Test("a mention resolved for a follow-up lands on its user turn")
  func mentionLandsOnTheDeliveredTurn() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Mentions")
    let id = try environment.queueFollowUp("read @docs/", in: conversation.id)
    let prompt = environment.mentionedFollowUp(id, text: "read @docs/", in: conversation.id)
    #expect(prompt.contains("read @docs/"))
    var snapshot = try #require(
      try JSONDecoder().decode(
        ContextSnapshot.self,
        from: Data(#"{"message_id":"x","mention":"docs/","text":"notes","files":[]}"#.utf8)))
    snapshot.messageID = MessageID(id.rawValue)
    _ = try environment.conversations.append(.contextSnapshot(snapshot), to: conversation.id)
    try environment.deliverFollowUp(id, in: conversation.id)
    let state = try await environment.currentTranscript(for: conversation.id)
    #expect(state.messages.last?.mentions.map(\.mention) == ["docs/"])
  }

  @Test("a plain-chat follow-up goes even when its conversation is not open")
  func drainsInTheBackground() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    try environment.servers.save(
      ServerConfig(
        name: "Nowhere", baseURL: URL(string: "http://127.0.0.1:9")!, defaultModel: "m"))
    let first = try environment.conversations.createConversation(title: "A")
    _ = try environment.conversations.createConversation(title: "B")
    try environment.queueFollowUp("while you are away", in: first.id)

    await environment.drainAllFollowUps()
    let state = try await environment.currentTranscript(for: first.id)
    #expect(state.messages.first?.text == "while you are away")
    #expect(state.queuedPrompts.isEmpty)
  }

  @Test("a queued message survives a restart, because it is in the record")
  func survivesARestart() throws {
    let secrets = InMemorySecretStore()
    let path = FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-follow-up-\(UUID().uuidString).sqlite").path
    let conversationID: ConversationID
    do {
      let store = ConversationStore(
        record: try WhelkRecord.open(path: path, secrets: secrets, deviceSecrets: nil),
        projector: RustProjector())
      conversationID = try store.createConversation(title: "Restart").id
      _ = try store.append(
        .promptQueued(PromptQueued(queueID: QueueID("q1"), text: "later", reason: .followUp)),
        to: conversationID)
    }
    let reopened = ConversationStore(
      record: try WhelkRecord.open(path: path, secrets: secrets, deviceSecrets: nil),
      projector: RustProjector())
    let state = try reopened.transcript(for: conversationID)
    #expect(state.queuedPrompts.map(\.text) == ["later"])
    #expect(state.queuedPrompts.first?.state == .queued)
  }
}
