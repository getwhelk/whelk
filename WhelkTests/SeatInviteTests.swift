import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Seat invite flow", .serialized)
@MainActor
struct SeatInviteTests {
  private let hubA = URL(string: "http://hub-a.local:4096")!
  private let hubB = URL(string: "http://hub-b.local:4096")!

  private func invite(_ url: URL) -> SeatInvite {
    SeatInvite(url: url.absoluteString, code: "invite-123", label: "Acme")
  }

  @Test("opening a seat invite stashes it and saves no server")
  func openStashesWithoutSaving() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    environment.openSeatInvite(invite(hubA))
    #expect(
      try environment.servers.agentServers().isEmpty,
      "a whelk://seat link must not save a server before the user confirms")
    #expect(environment.pendingSeatInvite?.code == "invite-123")
    #expect(environment.consumePendingSeatInvite()?.code == "invite-123")
    #expect(environment.pendingSeatInvite == nil, "consuming clears the pending invite")
  }

  @Test("renewal targets the recorded issuing server, not the first hub")
  func renewsAgainstTheIssuer() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    environment.applyRoster([
      (url: hubA, token: nil, name: "Hub A", kind: .whelkHub, workspace: nil),
      (url: hubB, token: nil, name: "Hub B", kind: .whelkHub, workspace: nil),
    ])
    let store = SeatStore(secrets: InMemorySecretStore())

    #expect(
      environment.issuingServer(store: store)?.url == hubA,
      "with no issuer it falls back to the first hub")
    try store.setIssuer(hubB.absoluteString)
    #expect(
      environment.issuingServer(store: store)?.url == hubB,
      "a recorded issuer wins over the first hub")
  }

  @Test("an issuer whose row was removed does not renew against a stranger")
  func removedIssuerRenewsNowhere() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    environment.applyRoster([
      (url: hubA, token: nil, name: "Hub A", kind: .whelkHub, workspace: nil)
    ])
    let store = SeatStore(secrets: InMemorySecretStore())
    try store.setIssuer(hubB.absoluteString)
    #expect(
      environment.issuingServer(store: store) == nil,
      "renewing against a removed issuer would lapse the seat")
  }

  @Test("a trailing-slash issuer still matches its server row")
  func issuerMatchesAcrossTrailingSlash() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    environment.applyRoster([
      (url: hubA, token: nil, name: "Hub A", kind: .whelkHub, workspace: nil)
    ])
    let store = SeatStore(secrets: InMemorySecretStore())
    try store.setIssuer(hubA.absoluteString + "/")
    #expect(
      environment.issuingServer(store: store)?.url == hubA,
      "a slash the server field round-tripped must not orphan the seat")
  }

  @Test("a corrupt issuer renews nowhere rather than against the first hub")
  func corruptIssuerRenewsNowhere() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    environment.applyRoster([
      (url: hubA, token: nil, name: "Hub A", kind: .whelkHub, workspace: nil)
    ])
    let store = SeatStore(secrets: InMemorySecretStore())
    try store.setIssuer("not a url")
    #expect(
      environment.issuingServer(store: store) == nil,
      "a recorded-but-unreadable issuer must not fall back to a stranger")
  }
}
