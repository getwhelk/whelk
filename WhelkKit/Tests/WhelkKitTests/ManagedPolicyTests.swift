import Foundation
import Testing

@testable import WhelkKit

@Suite("Managed policy")
struct ManagedPolicyTests {
  private struct Fixture {
    let root: [String: Any]

    var roots: [TrustedRoot] {
      (root["roots"] as? [[String: Any]] ?? []).map {
        TrustedRoot(
          kid: $0["kid"] as? String ?? "", publicKeyHex: $0["public_key_hex"] as? String ?? "")
      }
    }

    var now: Int64 { (root["now"] as? NSNumber)?.int64Value ?? 0 }

    func envelope(_ name: String) -> String { root[name] as? String ?? "" }

    var policy: [String: Any] { root["policy"] as? [String: Any] ?? [:] }
  }

  private func fixture() throws -> Fixture {
    let url = try #require(
      Bundle.module.url(
        forResource: "managed-policy", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared managed-policy fixture"
    )
    return Fixture(
      root: try #require(
        try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any]))
  }

  private func store(_ fixture: Fixture) -> TeamPolicyStore {
    let now = fixture.now
    return TeamPolicyStore(
      defaults: UserDefaults(suiteName: "app.whelk.tests.managed-\(UUID())")!,
      roots: fixture.roots, clock: { now })
  }

  @Test func theSignedPolicyVerifiesAndDecodesToTheFixturePolicy() throws {
    let fixture = try fixture()
    let status = verifyManagedPolicy(
      envelope: fixture.envelope("signed"), now: fixture.now, roots: fixture.roots)
    guard case .valid(let managed) = status else {
      Issue.record("the signed fixture was refused: \(status)")
      return
    }
    #expect(managed.org == fixture.root["org"] as? String)
    #expect(managed.iat == (fixture.root["iat"] as? NSNumber)?.int64Value)
    #expect(managed.exp == (fixture.root["exp"] as? NSNumber)?.int64Value)
    let expected = fixture.policy
    #expect(managed.policy.lockServers == expected["lock_servers"] as? Bool)
    #expect(managed.policy.allowCloud == expected["allow_cloud"] as? Bool)
    #expect(managed.policy.connectorAllowlist == expected["connector_allowlist"] as? [String])
    #expect(
      managed.policy.autonomyCeiling.map { approvalRungWire(rung: $0) }
        == expected["autonomy_ceiling"] as? String)
    #expect(
      managed.policy.retentionDays.map(Int.init)
        == (expected["retention_days"] as? NSNumber)?.intValue)
  }

  @Test(arguments: ["tampered", "wrong_key", "expired", "another_org", "not_a_policy"])
  func eachBadFormIsRefused(_ name: String) throws {
    let fixture = try fixture()
    let status = verifyManagedPolicy(
      envelope: fixture.envelope(name), now: fixture.now, roots: fixture.roots)
    guard case .invalid = status else {
      Issue.record("\(name) verified, but it must be refused")
      return
    }
  }

  @Test(arguments: ["tampered", "older"])
  func aLaterAnswerNeverReplacesTheLastGoodPolicy(_ name: String) throws {
    let fixture = try fixture()
    let signed = fixture.envelope("signed")
    let next = managedPolicyAfter(
      stored: signed, answer: fixture.envelope(name), now: fixture.now, roots: fixture.roots)
    #expect(next == signed)
  }

  @Test func theStoreAdoptsAGoodAnswerAndKeepsItOverABadOne() throws {
    let fixture = try fixture()
    let store = store(fixture)

    #expect(store.adoptManagedAnswer(nil) == nil)
    #expect(store.managedEnvelope() == nil)
    #expect(store.effectivePolicy() == unmanagedPolicy())

    let adopted = try #require(store.adoptManagedAnswer(fixture.envelope("signed")))
    #expect(adopted.org == "acme")
    #expect(store.managedEnvelope() == fixture.envelope("signed"))

    for bad in ["tampered", "older", "wrong_key"] {
      #expect(store.adoptManagedAnswer(fixture.envelope(bad))?.iat == adopted.iat)
    }
    #expect(store.adoptManagedAnswer(nil)?.iat == adopted.iat)

    let effective = store.effectivePolicy()
    #expect(effective.setBy == "acme")
    #expect(effective.lockServers)
    #expect(!effective.allowCloud)
    #expect(effective.autonomyCeiling == .writes)
    #expect(effective.retentionDays == 30)
  }

  @Test func theRosterKeepsOnlyItsLockAndAllowlistBesideTheManagedPolicy() throws {
    let fixture = try fixture()
    let store = store(fixture)
    store.setPolicyJSON(
      encodePolicy(
        policy: TeamPolicy(
          setBy: "Field Ops", lockServers: false, allowCloud: false, connectorAllowlist: ["slack"],
          autonomyCeiling: .everyAction, retentionDays: 1)))
    let rosterOnly = store.effectivePolicy()
    #expect(rosterOnly.allowCloud)
    #expect(rosterOnly.autonomyCeiling == nil)
    #expect(rosterOnly.retentionDays == nil)
    #expect(rosterOnly.connectorAllowlist == ["slack"])
    #expect(store.retentionCutoffMs() == nil)

    store.adoptManagedAnswer(fixture.envelope("signed"))
    let both = store.effectivePolicy()
    #expect(both.setBy == "acme")
    #expect(!both.allowCloud)
    #expect(store.retentionCutoffMs() == fixture.now * 1000 - 30 * 86_400_000)
  }

  @Test func theFetchAnswersTheBodyOnSuccessAndNothingOtherwise() async throws {
    let fixture = try fixture()
    let host = "managed-policy-fetch.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/enterprise/policy": [
          .http(status: 200, body: Data(fixture.envelope("signed").utf8)),
          .http(status: 404, body: Data("not found".utf8)),
        ]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let session = URLSession(configuration: config)
    let base = URL(string: "http://\(host):41235")!

    let first = await ManagedPolicyClient.fetch(baseURL: base, token: "t", urlSession: session)
    #expect(first == fixture.envelope("signed"))
    let second = await ManagedPolicyClient.fetch(baseURL: base, token: "t", urlSession: session)
    #expect(second == nil)
  }

  @Test func pruneDeletesOnlyConversationsOlderThanTheCutoff() throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let old = try store.createConversation(
      title: "Old", createdAt: Date(timeIntervalSince1970: 1_000))
    let new = try store.createConversation(
      title: "New", createdAt: Date(timeIntervalSince1970: 3_000))

    let pruned = try store.pruneConversations(updatedBeforeMs: 2_000_000)

    #expect(pruned == [old.id])
    #expect(try store.conversation(id: old.id) == nil)
    #expect(try store.conversation(id: new.id) != nil)
  }
}
