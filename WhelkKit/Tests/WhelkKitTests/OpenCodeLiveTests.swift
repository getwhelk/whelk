import Foundation
import Testing

@testable import WhelkKit

@Suite(
  "OpenCode live smoke",
  .enabled(if: ProcessInfo.processInfo.environment["WHELK_OPENCODE_URL"] != nil))
struct OpenCodeLiveTests {

  @Test("mint a session, run a real text turn, reach done", .timeLimit(.minutes(3)))
  func liveTextTurn() async throws {
    let environment = ProcessInfo.processInfo.environment
    let rawURL = try #require(environment["WHELK_OPENCODE_URL"])
    let baseURL = try #require(URL(string: rawURL))
    let model = environment["WHELK_OPENCODE_MODEL"] ?? ""

    let sessionID = try await OpenCodeAdapter.createSession(baseURL: baseURL).id
    let adapter = OpenCodeAdapter(baseURL: baseURL, sessionID: sessionID)
    let request = ChatRequest(
      model: model,
      messages: [
        ChatMessage(
          role: .user,
          content: "Reply with exactly one short sentence about whelks. Do not use any tools."
        )
      ]
    )

    var events: [SessionEvent] = []
    for await event in adapter.stream(request) {
      events.append(event)
    }

    #expect(events.contains { if case .messageStart = $0 { true } else { false } })
    let text = events.compactMap { event -> String? in
      if case .messageDelta(let delta) = event, delta.channel == .text { return delta.text }
      return nil
    }.joined()
    #expect(!text.isEmpty, "a real reply should have streamed; events: \(events.count)")
    #expect(
      !events.contains { if case .error = $0 { true } else { false } },
      "no error events expected on the happy path")
    #expect(events.last == .done(Done()))
  }
}
