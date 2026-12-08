import Testing
import WhelkKit

@testable import Whelk

@Suite("Connector reach")
struct ConnectorReachParityTests {
  @Test("each policy renders the sentence whelk-core holds")
  func eachPolicyMatchesTheCore() throws {
    let wires: [WhelkHubAdapter.ConnectorEgressWire] = [
      .init(policy: "declared", hosts: ["api.github.com", "github.com"]),
      .init(policy: "configured", hosts: nil),
      .init(policy: "caller_named", hosts: nil),
      .init(policy: "none", hosts: nil),
    ]
    for wire in wires {
      let core = try #require(
        connectorEgressCopy(
          egress: connectorEgressFromWire(policy: wire.policy, hosts: wire.hosts)))
      let reach = try #require(connectorReach(wire))
      #expect(reach.label == core.label)
      #expect(reach.sentence == core.sentence)
    }
  }

  @Test("the declared label names each host")
  func theDeclaredLabelNamesEachHost() {
    let reach = connectorReach(.init(policy: "declared", hosts: ["api.frankfurter.dev"]))
    #expect(reach?.label == "Reaches api.frankfurter.dev")
  }

  @Test("an unknown, missing or hostless egress claims nothing")
  func anUnstatedEgressClaimsNothing() {
    #expect(connectorReach(nil) == nil)
    #expect(connectorReach(.init(policy: "mesh", hosts: nil)) == nil)
    #expect(connectorReach(.init(policy: nil, hosts: nil)) == nil)
    #expect(connectorReach(.init(policy: "declared", hosts: [])) == nil)
  }
}
