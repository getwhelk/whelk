import Foundation
import Testing

@testable import WhelkKit

@Suite("Folded state fixture")
struct FoldStateFixtureTests {
  private func fixture() throws -> (raw: [String: Any], state: TranscriptState) {
    let url = try #require(
      Bundle.module.url(
        forResource: "fold-state", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing the shared fold-state fixture"
    )
    let data = try Data(contentsOf: url)
    let raw = try #require(
      JSONSerialization.jsonObject(with: data) as? [String: Any],
      "the fixture is a JSON object"
    )
    let state = try JSONDecoder().decode(TranscriptState.self, from: data)
    return (raw, state)
  }

  @Test("the fixture's field set is the one this mirror was written against")
  func fieldSetIsPinned() throws {
    let (raw, _) = try fixture()

    #expect(
      Set(raw.keys) == [
        "messages", "boundaries", "turn_error",
        "pending_permission", "queued_prompts", "phase", "councils",
      ],
      """
      the fold's state gained or lost a field. Add it to this mirror and to \
      Kotlin's in the same change, then update this set: a field only the core \
      names is one every client drops in silence.
      """
    )

    let message = try #require(
      (raw["messages"] as? [[String: Any]])?.first, "the fixture holds a message")
    #expect(
      Set(message.keys) == [
        "id", "role", "model", "server", "supersedes", "segments",
        "stop_reason", "usage", "error", "started_at_ms", "first_delta_at_ms",
        "ended_at_ms", "output_tokens", "mentions",
      ],
      "the folded message gained or lost a field; the same applies"
    )

    let boundary = try #require(
      (raw["boundaries"] as? [[String: Any]])?.first, "the fixture holds a boundary")
    #expect(
      Set(boundary.keys) == [
        "armed", "harness", "host", "workspace", "session_id",
        "seeded_from_transcript", "after_message_count",
      ],
      "TranscriptBoundary gained or lost a field"
    )

    let queued = try #require(
      (raw["queued_prompts"] as? [[String: Any]])?.first, "the fixture holds a queued prompt")
    #expect(
      Set(queued.keys) == ["id", "text", "reason", "not_before", "state"],
      "QueuedPrompt gained or lost a field"
    )

    let segments = try #require(
      message["segments"] as? [[String: Any]], "the message holds segments")
    let toolCall = try #require(
      segments.compactMap { $0["ToolCall"] as? [String: Any] }.first,
      "the fixture holds a tool call segment"
    )
    #expect(
      Set(toolCall.keys) == [
        "id", "name", "arguments", "status", "result", "parts", "model_view", "source",
      ],
      "ToolCallView gained or lost a field"
    )
  }

  @Test("every field in the fixture arrives through this mirror")
  func everyFieldDecodes() throws {
    let (_, state) = try fixture()

    #expect(state.messages.count == 1)
    #expect(state.boundaries.count == 1)
    #expect(state.isStreaming)
    #expect(state.turnError != nil)
    #expect(state.pendingPermission != nil)
    #expect(state.queuedPrompts.count == 1)
    #expect(state.phase.isRunning, "a parked turn is running")
    #expect(state.phase == .awaitingApproval, "the canonical phase is the one source")
    #expect(state.phase.isRunning)

    let message = try #require(state.messages.first)
    #expect(message.id.rawValue == "m1")
    #expect(message.role == .assistant)
    #expect(message.model == "qwen3")
    #expect(message.server == "http://hub.local:41235")
    #expect(message.supersedes?.rawValue == "m0")
    #expect(message.segments.count == 3, "every Segment variant is covered")
    #expect(message.stopReason != nil)
    #expect(message.usage?.totalTokens == 33)
    #expect(message.error != nil)
    #expect(message.startedAtMs == 1_700_000_000_000)
    #expect(message.firstDeltaAtMs == 1_700_000_000_500)
    #expect(message.endedAtMs == 1_700_000_001_000)
    #expect(message.outputTokens == 42)
    #expect(message.mentions.count == 1, "RD-631's field, which Kotlin dropped")
    guard case .toolCall(let call) = try #require(message.segments.last) else {
      Issue.record("the last segment is the tool call")
      return
    }
    #expect(
      call.modelView
        == ModelView(
          fields: ["items.title"],
          file: ".whelk/results/s1/t1.txt",
          redacted: [Redacted(rule: "github-token", count: 1)]
        )
    )

    let boundary = try #require(state.boundaries.first)
    #expect(boundary.armed)
    #expect(boundary.harness == "whelk_daemon")
    #expect(boundary.host == "http://hub.local:41235")
    #expect(boundary.workspace == "/w")
    #expect(boundary.sessionId == "s1")
    #expect(boundary.seededFromTranscript)
    #expect(boundary.afterMessageCount == 1)

    let queued = try #require(state.queuedPrompts.first)
    #expect(queued.id.rawValue == "q1")
    #expect(queued.text == "later")
    #expect(queued.notBefore == 1_700_000_001)
    #expect(queued.reason == .followUp)
    #expect(queued.state == .failed)
  }
}
