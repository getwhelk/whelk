import Foundation
import Testing

@testable import WhelkKit

@Suite("Plugin catalog decoding")
struct PluginCatalogDecodingTests {

  private func decode(_ json: String) throws -> [WhelkHubAdapter.PluginCatalogEntry] {
    try #require(WhelkHubAdapter.decodePluginCatalog(body: json))
  }

  @Test("a catalog body decodes each row with its fields")
  func aCatalogBodyDecodes() throws {
    let plugins = try decode(
      """
      {"plugins":[
        {"id":"frankfurter","name":"Exchange rates","summary":"Daily reference rates.",
         "description":"Reads the Frankfurter reference rates.","category":"finance",
         "publisher":"Whelk","homepage":"https://example.com","icon":"dollarsign.circle",
         "boundary":"your_network","private":false,"tier":"verified","license":"apache",
         "paid":false,"egress":{"policy":"declared","hosts":["api.frankfurter.dev"]},
         "reaches":["api.frankfurter.dev"],"installed":true,"enabled":true,"approved":true}]}
      """)

    #expect(plugins.count == 1)
    let plugin = plugins[0]
    #expect(plugin.id == "frankfurter")
    #expect(plugin.name == "Exchange rates")
    #expect(plugin.summary == "Daily reference rates.")
    #expect(plugin.category == "finance")
    #expect(plugin.publisher == "Whelk")
    #expect(plugin.boundary == "your_network")
    #expect(plugin.isPrivate == false)
    #expect(plugin.tier == "verified")
    #expect(plugin.license == "apache")
    #expect(plugin.paid == false)
    #expect(
      plugin.egress
        == WhelkHubAdapter.PluginEgressWire(
          policy: "declared", hosts: ["api.frankfurter.dev"]))
    #expect(plugin.reaches == ["api.frankfurter.dev"])
    #expect(plugin.installed)
    #expect(plugin.enabled)
    #expect(plugin.approved)
  }

  @Test("a cloud, paid, private row decodes its trust fields")
  func aPaidCloudRowDecodes() throws {
    let plugins = try decode(
      """
      {"plugins":[
        {"id":"acme","name":"Acme","summary":"A cloud helper.","boundary":"cloud",
         "private":true,"tier":"unsigned","license":"enterprise","paid":true,
         "egress":null,"reaches":null,"installed":false,"enabled":false,"approved":false}]}
      """)

    #expect(plugins.count == 1)
    let plugin = plugins[0]
    #expect(plugin.boundary == "cloud")
    #expect(plugin.isPrivate)
    #expect(plugin.tier == "unsigned")
    #expect(plugin.license == "enterprise")
    #expect(plugin.paid)
    #expect(plugin.egress == nil)
    #expect(plugin.reaches == nil)
    #expect(plugin.installed == false)
  }

  @Test("the optional fields may be absent without losing the row")
  func absentOptionalFieldsKeepTheRow() throws {
    let plugins = try decode(
      """
      {"plugins":[
        {"id":"min","name":"Minimal","summary":"The least a row can be.","private":false,
         "tier":"community","paid":false,"installed":false,"enabled":false,"approved":false}]}
      """)

    #expect(plugins.count == 1)
    #expect(plugins[0].description == nil)
    #expect(plugins[0].category == nil)
    #expect(plugins[0].homepage == nil)
    #expect(plugins[0].boundary == nil)
    #expect(plugins[0].tier == "community")
  }

  @Test("a malformed body is refused rather than read as empty")
  func aMalformedBodyIsRefused() {
    #expect(WhelkHubAdapter.decodePluginCatalog(body: "not json") == nil)
  }
}
