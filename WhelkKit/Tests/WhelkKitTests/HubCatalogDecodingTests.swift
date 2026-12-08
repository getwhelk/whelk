import Foundation
import Testing

@testable import WhelkKit

@Suite("Hub catalog decoding")
struct HubCatalogDecodingTests {

  private func decode(_ json: String) throws -> [WhelkHubAdapter.ConnectorInfo] {
    try #require(hubConnectors(body: json))
  }

  @Test("a body with no enable state decodes, because a catalog has no session")
  func aSessionlessCatalogBodyDecodes() throws {
    let connectors = try decode(
      """
      {"connectors":[
        {"id":"fetch","display_name":"Fetch","badged":true,"cost_micros":9000}]}
      """)

    #expect(connectors.count == 1)
    #expect(connectors[0].id == "fetch")
    #expect(connectors[0].enabled == false, "no session means nothing is on")
    #expect(connectors[0].auth == "not_required")
    #expect(connectors[0].costMicros == 9000)
  }

  @Test("the field is still read when the server does send it")
  func anEnabledFlagIsStillRead() throws {
    let connectors = try decode(
      """
      {"connectors":[
        {"id":"fetch","display_name":"Fetch","badged":true,"enabled":true}]}
      """)

    #expect(connectors[0].enabled)
    #expect(
      connectors[0].costMicros == nil, "a server that never said is not a server that said free")
  }

  @Test("the access grant is read only where the server offers one")
  func theAccessGrantIsRead() throws {
    let connectors = try decode(
      """
      {"connectors":[
        {"id":"github","display_name":"GitHub","badged":true,"access":"read"},
        {"id":"weather","display_name":"Weather","badged":true}]}
      """)

    #expect(connectors[0].access == "read")
    #expect(connectors[1].access == nil)
  }

  @Test("the egress the server states is kept as it was sent")
  func theEgressIsKept() throws {
    let connectors = try decode(
      """
      {"connectors":[
        {"id":"markets","display_name":"Exchange rates","badged":true,
         "egress":{"policy":"declared","hosts":["api.frankfurter.dev"]}},
        {"id":"web_fetch","display_name":"Web fetch","badged":true,
         "egress":{"policy":"caller_named"}}]}
      """)

    #expect(
      connectors[0].egress
        == WhelkHubAdapter.ConnectorEgressWire(policy: "declared", hosts: ["api.frankfurter.dev"]))
    #expect(
      connectors[1].egress
        == WhelkHubAdapter.ConnectorEgressWire(policy: "caller_named", hosts: nil))
  }

  @Test("a missing or malformed egress costs the field, never the row")
  func aMalformedEgressKeepsTheRow() throws {
    let connectors = try decode(
      """
      {"connectors":[
        {"id":"old","display_name":"Old","badged":false},
        {"id":"odd","display_name":"Odd","badged":false,"egress":"declared"},
        {"id":"next","display_name":"Next","badged":false,"egress":{"policy":7,"hosts":"a"}}]}
      """)

    #expect(connectors.count == 3)
    #expect(connectors[0].egress == nil)
    #expect(connectors[1].egress == nil)
    #expect(connectors[2].egress == WhelkHubAdapter.ConnectorEgressWire(policy: nil, hosts: nil))
  }

  @Test("a quoted price is refused rather than read as a number")
  func aQuotedPriceIsRefused() {
    #expect(
      hubConnectors(
        body: """
          {"connectors":[
            {"id":"fetch","display_name":"Fetch","badged":true,"cost_micros":"9000"}]}
          """) == nil)
  }
}
