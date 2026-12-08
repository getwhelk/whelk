import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Watch a shared session", .serialized)
@MainActor
struct WatchSessionTests {
  private let hubA = URL(string: "http://hub-a.local:4096")!
  private let hubB = URL(string: "http://hub-b.local:4096")!

  @Test("a watch link is stashed until the sheet consumes it, and saves no server")
  func stashesTheLink() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let link = WatchLink(url: hubA.absoluteString, share: "shr_abc123", title: "whelk")
    environment.openWatchLink(link)
    #expect(try environment.servers.agentServers().isEmpty)
    #expect(environment.consumePendingWatchLink() == link)
    #expect(environment.pendingWatchLink == nil)
  }

  @Test("the server the link names is tried first, then the other servers")
  func ordersTheLinkHostFirst() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    environment.applyRoster([
      (url: hubA, token: "token-a", name: "Hub A", kind: .whelkHub, workspace: nil),
      (url: hubB, token: "token-b", name: "Hub B", kind: .whelkHub, workspace: nil),
    ])
    let link = WatchLink(url: hubB.absoluteString, share: "shr_abc123", title: nil)
    let candidates = environment.watchCandidates(for: link)
    #expect(candidates.map(\.baseURL.host) == ["hub-b.local", "hub-a.local"])
    #expect(candidates.first?.bearer == "token-b")
  }

  @Test("a link for a server this device does not hold finds nothing")
  func noServerFindsNothing() async {
    let model = WatchSessionModel()
    await model.watch(
      WatchLink(url: hubA.absoluteString, share: "shr_abc123", title: nil), candidates: [])
    #expect(model.phase == .notFound)
  }

  @Test("events fold in memory, and a revoked link ends the watch")
  func foldsAndEnds() throws {
    let model = WatchSessionModel()
    let id = MessageID("m1")
    model.apply(
      .events([
        .messageStart(MessageStart(messageID: id, role: .assistant)),
        .messageDelta(MessageDelta(messageID: id, channel: .text, text: "Reading the tests.")),
      ]))
    #expect(model.transcript.messages.map(\.text) == ["Reading the tests."])
    model.apply(.events([.messageEnd(MessageEnd(messageID: id, stopReason: .natural))]))
    #expect(model.transcript.messages.count == 1)
    #expect(!model.unreadable)
    model.apply(.revoked)
    #expect(model.phase == .revoked)
  }
}
