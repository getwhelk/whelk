import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

/// Opening a chat must never wait on the agent server. WHK-1827 shipped a New
/// Chat button that blocked on a stalling arm; WHK-1849 decouples opening from
/// arming so the chat appears at once and the agent attaches in the background.
/// A failed or slow arm leaves a working plain chat.
@Suite("Open chat never waits on the server", .serialized)
@MainActor
struct OpenChatNeverWaitsTests {
  private func withUnreachableHub() async -> AppEnvironment {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let hub = URL(string: "http://127.0.0.1:9")!
    _ = environment.applyRoster([
      (url: hub, token: "hub-token", name: "Hub", kind: .whelkHub, workspace: "/w")
    ])
    return environment
  }

  @Test("opening a chat returns at once even when the agent server stalls")
  func openingDoesNotWaitOnAStalledServer() async throws {
    let environment = await withUnreachableHub()
    let start = Date()
    let record = await environment.openingConversation(task: .general)
    let elapsed = Date().timeIntervalSince(start)
    #expect(record != nil, "New Chat must open a conversation, never nil")
    #expect(
      elapsed < 3,
      "Opening must not wait on the arm. It took \(elapsed)s; the arm connect alone is far longer.")
  }

  @Test("a chat survives an arm that never succeeds")
  func aChatSurvivesAFailedArm() async throws {
    let environment = await withUnreachableHub()
    let record = try #require(await environment.openingConversation(task: .general))
    // Let the background arm run and fail against the unreachable host.
    try await Task.sleep(nanoseconds: 1_000_000_000)
    let still = try environment.conversations.conversation(id: record.id)
    #expect(still != nil, "A failed arm must leave the chat in place, not delete it")
    #expect(
      still?.agentSessionId == nil,
      "An arm that never succeeds leaves a plain chat, not a half-armed one")
  }
}
