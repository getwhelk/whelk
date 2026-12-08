import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

/// The seat-pair golden path, headless: a device paired to a Whelk Server by
/// seat must open a chat on New Chat. This is the coverage that was missing
/// when WHK-1827 shipped a dead New Chat button to the nightly. The in-memory
/// seat store lets the test hold a real lease without the keychain.
@Suite("Seat-paired golden path", .serialized)
@MainActor
struct SeatPairedGoldenPathTests {
  private func seatPaired(to hub: URL) async -> AppEnvironment {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    // A successful seat-pair saves the hub with no token and stores a lease.
    _ = environment.saveAgentServer(kind: .whelkHub, url: hub, token: nil, matchingAddress: true)
    try? environment.seatStore.setIssuer(hub.absoluteString)
    if let sid = environment.hubServerID(forHost: hub) { try? environment.seatStore.setServer(sid) }
    try? environment.seatStore.setLease("test-seat-lease")
    return environment
  }

  @Test("the seat lease is the paired hub's chat credential")
  func theSeatLeaseIsTheChatCredential() async throws {
    let hub = URL(string: "http://127.0.0.1:9")!
    let environment = await seatPaired(to: hub)
    #expect(
      environment.hubBearer(forHost: hub) == "test-seat-lease",
      "the seat lease is presented as the bearer for the hub it is on")
    #expect(
      !environment.credentialedChatServers().isEmpty,
      "a seat-leased hub is a credentialed chat backend")
  }

  @Test("New Chat opens a conversation on a seat-paired hub")
  func newChatOpensOnASeatPairedHub() async throws {
    let hub = URL(string: "http://127.0.0.1:9")!
    let environment = await seatPaired(to: hub)
    let record = await environment.openingConversation(task: .general)
    #expect(record != nil, "New Chat must open a conversation on the seat-paired hub")
  }
}
