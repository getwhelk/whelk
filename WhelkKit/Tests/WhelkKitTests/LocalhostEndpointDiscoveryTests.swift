import Foundation
import Testing

@testable import WhelkKit

@Suite("Localhost endpoint discovery")
struct LocalhostEndpointDiscoveryTests {

  private func drain(_ discovery: LocalhostEndpointDiscovery) async -> [DiscoveredEndpoint] {
    var found: [DiscoveredEndpoint] = []
    for await endpoint in discovery.discover() { found.append(endpoint) }
    return found
  }

  @Test("answering ports become endpoints with the matching dialect")
  func answeringPortsDiscovered() async {
    let answering: Set<Int> = [1234, 11434]
    let discovery = LocalhostEndpointDiscovery(
      identity: { _ in nil },
      probe: { url in
        url.port.map(answering.contains) ?? false
      })

    let found = await drain(discovery)
    let byDialect = Dictionary(uniqueKeysWithValues: found.map { ($0.suggestedDialect, $0) })

    #expect(found.count == 2)
    #expect(byDialect[.lmStudio]?.url == URL(string: "http://127.0.0.1:1234"))
    #expect(byDialect[.ollama]?.url == URL(string: "http://127.0.0.1:11434"))
    #expect(byDialect[.vllm] == nil)
  }

  @Test("nothing listening yields an empty, finished stream")
  func nothingListening() async {
    let discovery = LocalhostEndpointDiscovery(identity: { _ in nil }, probe: { _ in false })
    let found = await drain(discovery)
    #expect(found.isEmpty)
  }

  @Test("a Whelk Server is named by its discovery record, not by an open port")
  func whelkServerFound() async {
    let asked = ProbedURLs()
    let discovery = LocalhostEndpointDiscovery(
      identity: { url in
        await asked.record(url)
        return #"{"whelk":"server","discovery":1,"auth":{"scheme":"bearer"}}"#
      },
      probe: { _ in false },
      subnetHosts: [])
    let found = await drain(discovery)
    #expect(found.count == 1)
    #expect(found.first?.isWhelkServer == true)
    #expect(found.first?.url == URL(string: "http://127.0.0.1:41235"))
    #expect(found.first?.name == "Whelk Server (127.0.0.1:41235)")
    #expect(await asked.urls.map(\.path) == ["/.well-known/whelk"])
  }

  @Test("a Whelk Server on the LAN is found by sweeping the subnet hosts")
  func whelkServerFoundOnLan() async {
    let discovery = LocalhostEndpointDiscovery(
      identity: { url in
        url.host() == "192.168.9.9"
          ? #"{"whelk":"server","discovery":1,"auth":{"scheme":"bearer"}}"#
          : nil
      },
      probe: { _ in false },
      subnetHosts: ["192.168.9.9", "192.168.9.10"])
    let found = await drain(discovery)
    #expect(found.count == 1)
    #expect(found.first?.isWhelkServer == true)
    #expect(found.first?.url == URL(string: "http://192.168.9.9:41235"))
  }

  @Test(
    "a token-protected server still answers discovery, and another service on the port does not")
  func whelkServerRecordDecides() async {
    for answer in ["<html>nginx</html>", #"{"error":"unauthorized"}"#] {
      let discovery = LocalhostEndpointDiscovery(
        identity: { _ in answer }, probe: { _ in false })
      let found = await drain(discovery)
      #expect(found.isEmpty, "\(answer) was taken for a Whelk Server")
    }
  }

  @Test("every known port is probed, and answers once")
  func allFlavorsProbed() async {
    let discovery = LocalhostEndpointDiscovery(identity: { _ in nil }, probe: { _ in true })
    let found = await drain(discovery).filter { !$0.isWhelkServer }

    let ports = Set(Dialect.allCases.flatMap(\.discoveryPorts))
    #expect(Set(found.compactMap { $0.url.port }) == ports)
    #expect(found.count == ports.count, "a shared port must not answer twice")

    let byPort = Dictionary(
      uniqueKeysWithValues: found.compactMap { endpoint in
        endpoint.url.port.map { ($0, endpoint.suggestedDialect) }
      })
    #expect(byPort[1234] == .lmStudio)
    #expect(byPort[11434] == .ollama)
    #expect(byPort[8000] == .vllm)
    #expect(byPort[3000] == .openWebUI)
    #expect(byPort[8081] == .mlxLM, "the port first run advises is mlx-lm's alone")
    #expect(byPort[8080] == .llamaCpp)
  }

  @Test("an mlx-lm left on 8080 is found and named")
  func mlxLeftOnTheSharedPort() async {
    let discovery = LocalhostEndpointDiscovery(
      identity: { _ in nil },
      probe: { url in
        url.port == 8080 && !url.path.contains("props")
      })

    let found = await drain(discovery)
    #expect(found.count == 1)
    #expect(found.first?.suggestedDialect == .mlxLM)
  }

  @Test("nothing listening on a shared port is asked once")
  func aDeadSharedPortIsAskedOnce() async {
    let probed = ProbedURLs()
    let discovery = LocalhostEndpointDiscovery(
      identity: { _ in nil },
      probe: { url in
        await probed.record(url)
        return false
      })
    _ = await drain(discovery)

    let onEightyEighty = await probed.urls.filter { $0.port == 8080 }
    #expect(onEightyEighty.count == 1, "a port that answers nothing is asked once")
    #expect(onEightyEighty.first?.path.contains("props") == false)
  }

  @Test("a server answering the identity route is named for it")
  func identityRouteDecidesTheSharedPort() async {
    let discovery = LocalhostEndpointDiscovery(
      identity: { _ in nil },
      probe: { url in
        url.port == 8080 && (url.path.contains("props") || url.path.contains("models"))
      })

    let found = await drain(discovery)
    #expect(found.count == 1)
    #expect(found.first?.suggestedDialect == .llamaCpp)
    #expect(found.first?.name.contains("llama.cpp") == true)
  }

  @Test("a shared port with no identity answer falls back to the claimant that has none")
  func sharedPortWithoutIdentityIsTheOtherClaimant() async {
    let discovery = LocalhostEndpointDiscovery(
      identity: { _ in nil },
      probe: { url in
        url.port == 8080 && !url.path.contains("props")
      })

    let found = await drain(discovery)
    #expect(found.count == 1)
    #expect(found.first?.suggestedDialect == .mlxLM)
  }

  @Test("the probe targets the dialect's models endpoint on the loopback host and port")
  func probeTargetsModelsEndpoint() async {
    let probed = ProbedURLs()
    let discovery = LocalhostEndpointDiscovery(
      identity: { _ in nil },
      probe: { url in
        await probed.record(url)
        return false
      })
    _ = await drain(discovery)

    let urls = await probed.urls
    #expect(urls.contains(URL(string: "http://127.0.0.1:1234/v1/models")!))
    #expect(urls.contains(URL(string: "http://127.0.0.1:11434/v1/models")!))
    #expect(urls.contains(URL(string: "http://127.0.0.1:3000/api/models")!))
  }

  @Test("a custom host is honored (LAN / tailnet probe)")
  func customHost() async {
    let discovery = LocalhostEndpointDiscovery(
      host: "100.64.0.1", identity: { _ in nil }, probe: { _ in true })
    let found = await drain(discovery)
    #expect(found.allSatisfy { $0.url.host == "100.64.0.1" })
  }

  private actor ProbedURLs {
    var urls: [URL] = []
    func record(_ url: URL) { urls.append(url) }
  }
}
