import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("New chat on a hub", .serialized)
@MainActor
struct NewChatOnHubTests {
  @Test("opening a new chat with only a whelk hub returns a conversation, not nil")
  func newChatOnHubOpensConversation() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()

    // A seat-paired client holds the operator's Whelk Server as its only chat
    // backend. Use an unreachable host so any arming fails fast, as it would on
    // a flaky network: New Chat must still open a plain chat, never return nil.
    let hub = URL(string: "http://127.0.0.1:9")!
    _ = environment.applyRoster([
      (url: hub, token: "hub-token", name: "Hub", kind: .whelkHub, workspace: nil)
    ])

    #expect(
      !environment.credentialedChatServers().isEmpty,
      "the paired hub is a credentialed chat backend")

    let record = await environment.openingConversation(task: .general)

    #expect(
      record != nil,
      "New Chat must open a conversation on the hub, not do nothing")
  }
}
