import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Team policy")
struct TeamPolicyTests {
  private func store() -> TeamPolicyStore {
    TeamPolicyStore(defaults: UserDefaults(suiteName: "app.whelk.tests.policy-\(UUID())")!)
  }

  @Test("an install with no policy is unmanaged and restricts nothing")
  func noPolicyIsUnmanaged() {
    let store = store()
    #expect(!store.isManaged)
    #expect(store.policyJSON() == nil)

    let policy = unmanagedPolicy()
    #expect(!policyIsRestrictive(policy: policy))
    #expect(policyAllowsConnector(policy: policy, connectorId: "github"))
    #expect(policyAllowsServerKind(policy: policy, kind: "anthropic"))
  }

  @Test("a policy round-trips through storage as the core's JSON")
  func aPolicyRoundTrips() {
    let store = store()
    let policy = TeamPolicy(
      setBy: "Acme",
      lockServers: true,
      allowCloud: false,
      connectorAllowlist: ["github"]
    )
    store.setPolicyJSON(encodePolicy(policy: policy))

    #expect(store.isManaged)
    let back = decodePolicy(json: store.policyJSON() ?? "")
    #expect(back == policy)
  }

  @Test("clearing a policy leaves the install unmanaged")
  func clearingLeavesUnmanaged() {
    let store = store()
    store.setPolicyJSON(
      encodePolicy(
        policy: TeamPolicy(
          setBy: nil, lockServers: true, allowCloud: true, connectorAllowlist: nil
        )))
    #expect(store.isManaged)

    for empty in [nil, ""] as [String?] {
      store.setPolicyJSON(empty)
      #expect(!store.isManaged, "\(String(describing: empty)) left a policy behind")
    }
  }

  @Test("an unreadable policy fails open rather than closed")
  func unreadableFailsOpen() {
    for junk in ["", "{", "null", "not json", "[]"] {
      let policy = decodePolicy(json: junk)
      #expect(
        !policyIsRestrictive(policy: policy),
        "\(junk.debugDescription) decoded to a restrictive policy"
      )
    }
  }

  @Test("no allowlist means every connector; an empty one means none")
  func allowlistBoundaries() {
    let all = TeamPolicy(setBy: nil, lockServers: false, allowCloud: true, connectorAllowlist: nil)
    #expect(policyAllowsConnector(policy: all, connectorId: "anything"))

    let none = TeamPolicy(setBy: nil, lockServers: false, allowCloud: true, connectorAllowlist: [])
    #expect(!policyAllowsConnector(policy: none, connectorId: "github"))
    #expect(policyIsRestrictive(policy: none))
  }

  @Test("the cloud kill switch stops cloud kinds only")
  func killSwitchScope() {
    let off = TeamPolicy(setBy: nil, lockServers: false, allowCloud: false, connectorAllowlist: nil)
    #expect(!policyAllowsServerKind(policy: off, kind: ServerKind.anthropic.rawValue))
    for kind in [ServerKind.openAICompat, .onDevice, .opencode, .whelkHub] {
      #expect(
        policyAllowsServerKind(policy: off, kind: kind.rawValue),
        "\(kind.rawValue) was blocked by the cloud kill switch"
      )
    }
  }
}
