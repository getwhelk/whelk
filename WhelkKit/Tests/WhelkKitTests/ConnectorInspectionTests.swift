import Foundation
import Testing

@testable import WhelkKit

@Suite("Connector inspection")
struct ConnectorInspectionTests {

  private func transcript(_ events: [SessionEvent]) throws -> TranscriptState {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()
    try store.appendBatch(events, to: conversation.id)
    return try store.transcript(for: conversation.id)
  }

  private func toolCall(
    _ callID: String,
    name: String,
    connector: String?,
    badged: Bool = true,
    arguments: String = "{}",
    result: String = "ok",
    messageID: String
  ) -> [SessionEvent] {
    [
      .toolCallStart(
        ToolCallStart(
          toolCallID: ToolCallID(callID),
          messageID: MessageID(messageID),
          name: name,
          source: connector.map { ToolSource(connectorID: $0, badged: badged) }
        )),
      .toolCallUpdate(
        ToolCallUpdate(
          toolCallID: ToolCallID(callID),
          argumentsFragment: arguments
        )),
      .toolCallEnd(
        ToolCallEnd(
          toolCallID: ToolCallID(callID),
          status: .completed,
          result: result
        )),
    ]
  }

  private func turn(_ messageID: String, tools: [[SessionEvent]]) -> [SessionEvent] {
    var events: [SessionEvent] = [
      .messageStart(MessageStart(messageID: MessageID(messageID), role: .assistant))
    ]
    events += tools.flatMap { $0 }
    events.append(.messageEnd(MessageEnd(messageID: MessageID(messageID), stopReason: .natural)))
    return events
  }

  @Test("calls are grouped by the connector that ran them")
  func groupsByConnector() throws {
    let state = try transcript(
      turn(
        "m1",
        tools: [
          toolCall("c1", name: "notion.search", connector: "notion", messageID: "m1"),
          toolCall("c2", name: "read_file", connector: nil, messageID: "m1"),
          toolCall("c3", name: "notion.fetch", connector: "notion", messageID: "m1"),
        ]))

    let groups = ConnectorInspection.groups(for: state)
    #expect(groups.count == 2)
    let notion = try #require(groups.first { $0.connectorID == "notion" })
    #expect(notion.calls.count == 2)
    #expect(notion.badged)

    let local = try #require(groups.first { $0.connectorID == nil })
    #expect(local.calls.map(\.name) == ["read_file"])
    #expect(!local.badged)
  }

  @Test("the most recently used connector sorts first, not the first-used one")
  func ordersByRecency() throws {
    let state = try transcript(
      turn(
        "m1",
        tools: [
          toolCall("c1", name: "notion.search", connector: "notion", messageID: "m1")
        ])
        + turn(
          "m2",
          tools: [
            toolCall("c2", name: "github.list_prs", connector: "github", messageID: "m2")
          ])
    )

    let groups = ConnectorInspection.groups(for: state)
    #expect(groups.map(\.id) == ["github", "notion"])
  }

  @Test("calls within a connector are newest first")
  func newestCallFirst() throws {
    let state = try transcript(
      turn(
        "m1",
        tools: [
          toolCall("c1", name: "notion.search", connector: "notion", messageID: "m1"),
          toolCall("c2", name: "notion.fetch", connector: "notion", messageID: "m1"),
        ]))

    let notion = try #require(ConnectorInspection.groups(for: state).first)
    #expect(notion.calls.map(\.name) == ["notion.fetch", "notion.search"])
  }

  @Test("arguments and results survive verbatim")
  func payloadsAreVerbatim() throws {
    let raw = #"{"query":"a \"quoted\" thing","limit":5}"#
    let state = try transcript(
      turn(
        "m1",
        tools: [
          toolCall(
            "c1", name: "notion.search", connector: "notion",
            arguments: raw, result: "1 result", messageID: "m1"
          )
        ]))

    let call = try #require(ConnectorInspection.groups(for: state).first?.calls.first)
    #expect(call.arguments == raw)
    #expect(call.result == "1 result")
    #expect(call.status == .completed)
    #expect(!call.failed)
  }

  @Test("a transcript with no tool calls yields no groups")
  func noToolCalls() throws {
    let state = try transcript(turn("m1", tools: []))
    #expect(ConnectorInspection.groups(for: state).isEmpty)
  }
}
