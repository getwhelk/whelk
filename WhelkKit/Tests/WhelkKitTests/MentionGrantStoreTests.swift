import Foundation
import Testing

@testable import WhelkKit

@Suite("Mention grants")
struct MentionGrantStoreTests {

  private func store() throws -> MentionGrantStore {
    let path = NSTemporaryDirectory() + "whelk-grants-\(UUID().uuidString).sqlite"
    return MentionGrantStore(
      record: try WhelkRecord.open(path: path, secrets: InMemorySecretStore(), deviceSecrets: nil))
  }

  @Test("a grant is recorded, listed oldest first, and revoked")
  func roundTrip() throws {
    let grants = try store()
    #expect(try grants.grants().isEmpty)

    try grants.add(
      MentionGrantRecord(
        id: "g2", name: "Notes", token: "bookmark-notes",
        grantedAt: Date(timeIntervalSince1970: 200)))
    try grants.add(
      MentionGrantRecord(
        id: "g1", name: "Source", token: "bookmark-source",
        grantedAt: Date(timeIntervalSince1970: 100)))

    let held = try grants.grants()
    #expect(
      held.map(\.id) == ["g1", "g2"],
      "oldest first, which is the order they were granted in")
    #expect(held[0].name == "Source")
    #expect(held[0].token == "bookmark-source")

    try grants.remove(id: "g1")
    #expect(try grants.grants().map(\.id) == ["g2"], "revoking one leaves the other")
  }

  @Test("granting the same folder twice is one grant")
  func sameFolderIsOneGrant() throws {
    let grants = try store()
    try grants.add(
      MentionGrantRecord(
        id: "g1", name: "Source", token: "same-bookmark",
        grantedAt: Date(timeIntervalSince1970: 100)))
    try grants.add(
      MentionGrantRecord(
        id: "g-other", name: "Source, renamed", token: "same-bookmark",
        grantedAt: Date(timeIntervalSince1970: 900)))

    let held = try grants.grants()
    #expect(held.count == 1, "one folder, one grant")
    #expect(held[0].id == "g1", "the first id stands, so a revoke still aims")
    #expect(
      held[0].name == "Source, renamed",
      "the name follows, because a folder can be renamed under a bookmark")
    #expect(
      held[0].grantedAt == Date(timeIntervalSince1970: 100),
      "the grant is as old as it is; re-picking does not refresh it")
  }

  @Test("the granted date survives a round trip")
  func dateSurvives() throws {
    let grants = try store()
    let when = Date(timeIntervalSince1970: 1_700_000_000)
    try grants.add(MentionGrantRecord(id: "g1", name: "Notes", token: "b", grantedAt: when))
    #expect(try grants.grants()[0].grantedAt == when)
  }
}
