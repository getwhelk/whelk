import Testing

@testable import Whelk

@Suite("Connector tier label")
struct ConnectorTierLabelTests {
  @Test("the three known tiers each render a label")
  func knownTiersRender() {
    #expect(connectorTierLabel("unsigned") == "Unsigned")
    #expect(connectorTierLabel("community") == "Community")
    #expect(connectorTierLabel("verified") == "Verified")
  }

  @Test("an unknown tier renders nothing, so the badge and the accessibility label both drop it")
  func unknownTierIsDropped() {
    #expect(connectorTierLabel("platinum") == nil)
    #expect(connectorTierLabel("") == nil)
  }
}
