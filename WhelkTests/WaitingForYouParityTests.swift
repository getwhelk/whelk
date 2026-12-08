import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("The Waiting for you list")
struct WaitingForYouParityTests {
  private func cases() throws -> [[String: Any]] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/waiting-for-you.json")
    let root = try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    return try #require(root["cases"] as? [[String: Any]])
  }

  private func eventJSON(_ value: Any) throws -> String {
    if let text = value as? String { return text }
    return String(decoding: try JSONSerialization.data(withJSONObject: value), as: UTF8.self)
  }

  private func sessions(_ item: [String: Any]) throws -> [WaitingSession] {
    try (item["sessions"] as! [[String: Any]]).map { session in
      WaitingSession(
        conversationId: session["conversation_id"] as! String,
        title: session["title"] as! String,
        events: try (session["events"] as! [[String: Any]]).map { row in
          TimedEvent(
            timestampMs: (row["timestamp_ms"] as? NSNumber)?.int64Value,
            eventJson: try eventJSON(row["event"]!))
        })
    }
  }

  private func key(_ label: WaitLabel) -> String {
    switch label {
    case .send: "send"
    case .post: "post"
    case .push: "push"
    case .openPr: "open_pr"
    case .merge: "merge"
    case .fetch: "fetch"
    case .answer: "answer"
    case .approve: "approve"
    }
  }

  private func json(_ list: WaitingList) -> NSDictionary {
    [
      "items": list.items.map { item -> NSDictionary in
        [
          "conversation_id": item.conversationId,
          "session_title": item.sessionTitle,
          "request_id": item.requestId,
          "label": key(item.label),
          "waits_on": item.waitsOn,
          "asked_at_ms": item.askedAtMs.map { NSNumber(value: $0) } ?? NSNull(),
        ]
      },
      "unreadable": list.unreadable,
    ]
  }

  @Test("the list gives the core's answer for every shared case")
  func sharedCases() throws {
    let cases = try cases()
    #expect(cases.count == 17, "the shared waiting fixture changed; update all three suites")
    for item in cases {
      let list = waitingForYou(sessions: try sessions(item))
      #expect(json(list) == (item["expect"] as! NSDictionary), "\(item["name"] as? String ?? "?")")
    }
  }

  private func parked(_ store: ConversationStore, title: String) throws -> ConversationRecord {
    let conversation = try store.createConversation(title: title)
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
        .toolCallStart(
          ToolCallStart(toolCallID: ToolCallID("t1"), messageID: MessageID("m1"), name: "bash")),
        .permissionRequest(
          PermissionRequest(
            requestID: PermissionRequestID("p1"), toolCallID: ToolCallID("t1"),
            title: "Run cargo test?",
            options: [
              PermissionOption(id: PermissionOptionID("once"), label: "Allow once", kind: .allow)
            ])),
      ], to: conversation.id)
    return conversation
  }

  @Test("a session armed on another device lists here, and an answer there takes it away")
  func answeredElsewhereLeaves() throws {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    let conversation = try parked(store, title: "Fix the build")
    _ = try store.createConversation(title: "Chat only")

    let before = WaitingForYou.fold(store)
    #expect(before.entries.map(\.sessionTitle) == ["Fix the build"])
    #expect(before.entries.first?.request.options.first?.label == "Allow once")
    #expect(before.entries.first?.label == .approve)

    _ = try store.applyRemoteEvent(
      conversationID: conversation.id, device: "other-device", seq: 99,
      timestampMillis: Int64(Date().timeIntervalSince1970 * 1000), typeTag: "permission_resolved",
      payload:
        #"{"type":"permission_resolved","request_id":"p1","resolution":"answered_elsewhere"}"#,
      chain: "")

    #expect(WaitingForYou.fold(store).entries.isEmpty)
  }
}
