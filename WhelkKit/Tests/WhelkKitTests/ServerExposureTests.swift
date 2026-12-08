import Foundation
import Testing

@testable import WhelkKit

@Suite("Server exposure classification")
struct ServerExposureTests {

  private func exposure(_ string: String) -> ServerExposure {
    ServerExposure(url: URL(string: string)!)
  }

  @Test(
    "loopback in every spelling is safe and silent",
    arguments: [
      "http://localhost:4096",
      "http://127.0.0.1:1234",
      "http://127.1.2.3:8080",
      "http://[::1]:4096",
    ])
  func loopback(_ url: String) {
    #expect(exposure(url) == .loopback)
    #expect(exposure(url).warning == nil)
  }

  @Test(
    "private, link-local, and tailnet addresses are LAN-trust",
    arguments: [
      "http://192.168.1.50:1234",
      "http://10.0.0.5:11434",
      "http://172.16.4.4:8080",
      "http://172.31.255.255:8080",
      "http://169.254.10.10:4096",
      "http://100.100.20.20:4096",
      "http://mac-studio.local:4096",
      "http://mac-studio:4096",
      "http://box.ts.net:4096",
      "http://[fe80::1]:4096",
      "http://[feb0::1]:4096",
      "http://[fd00::1]:4096",
    ])
  func privateNetwork(_ url: String) {
    #expect(exposure(url) == .privateNetwork)
    #expect(exposure(url).warning == nil)
  }

  @Test("172.32 is public — just outside RFC1918")
  func rfc1918UpperBoundExclusive() {
    #expect(exposure("http://172.32.0.1:8080") == .exposed)
  }

  @Test(
    "https is encrypted wherever the host lives",
    arguments: [
      "https://example.com",
      "https://1.2.3.4:8443",
      "https://mac-studio.local:4096",
    ])
  func encrypted(_ url: String) {
    #expect(exposure(url) == .encrypted)
    #expect(exposure(url).warning == nil)
  }

  @Test(
    "cleartext to a routable public host is the one risky case",
    arguments: [
      "http://example.com:4096",
      "http://agent.mydomain.io",
      "http://1.2.3.4:4096",
    ])
  func exposed(_ url: String) {
    #expect(exposure(url) == .exposed)
    #expect(exposure(url).isRisky)
    let warning = exposure(url).warning
    #expect(warning != nil)
    #expect(warning?.contains("HTTPS") == true)
  }

  @Test("an unclassifiable host stays quiet rather than crying wolf")
  func unknownHostIsSilent() {
    #expect(ServerExposure(url: URL(string: "http:///path")!) == .privateNetwork)
  }

  @Test(
    "a host written as a number is refused, not read as a LAN name",
    arguments: [
      "http://16843009:4096",
      "http://0x01010101:4096",
      "http://010.0.0.1:1234",
      "http://1.2.3.4.5:4096",
    ])
  func numericHostLiteral(_ url: String) {
    #expect(exposure(url) == .ambiguousHost)
    #expect(exposure(url).isRisky)
    #expect(exposure(url).warning != nil)
  }

  @Test("https to a numeric host is still encrypted, so it is allowed")
  func numericHostOverTLS() {
    #expect(exposure("https://16843009:4096") == .encrypted)
  }

  @Test("shared fixtures classify the same on both platforms")
  func sharedFixtures() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "server-exposure",
        withExtension: "jsonl",
        subdirectory: "Fixtures/security"
      ),
      "missing shared exposure fixtures"
    )
    let lines = try String(contentsOf: url, encoding: .utf8)
      .split(whereSeparator: \.isNewline)
      .filter { !$0.isEmpty }
    #expect(lines.count == 34)
    for line in lines {
      let sample = try JSONDecoder().decode(
        ExposureSample.self, from: Data(line.utf8)
      )
      let parsed = try #require(URL(string: sample.url), "unparseable fixture URL \(sample.url)")
      #expect(
        ServerExposure(url: parsed) == sample.expected,
        "\(sample.url) (\(sample.note))"
      )
    }
  }

  private struct ExposureSample: Decodable {
    let url: String
    let exposure: String
    let note: String

    var expected: ServerExposure {
      switch exposure {
      case "loopback": .loopback
      case "private": .privateNetwork
      case "encrypted": .encrypted
      case "exposed": .exposed
      case "ambiguous": .ambiguousHost
      case "tunneled": .tunneled
      default: fatalError("unknown exposure tag \(exposure)")
      }
    }
  }
}

@Suite("Public tunnel exposure")
struct PublicTunnelExposureTests {

  @Test("a Cloudflare quick tunnel is not merely encrypted")
  func cloudflareQuickTunnelIsTunnelled() throws {
    let url = try #require(URL(string: "https://brave-pine-tiger.trycloudflare.com/v1"))
    #expect(ServerExposure(url: url) == .tunneled)
    #expect(ServerExposure(url: url) != .encrypted, "encrypted is the answer this corrects")
  }

  @Test("the other one-command tunnels are named too")
  func theOtherServicesAreRecognized() throws {
    for host in [
      "abc123.ngrok.io", "abc123.ngrok-free.app", "abc123.ngrok.app",
      "abc.localhost.run", "abc.loca.lt", "abc.serveo.net",
    ] {
      let url = try #require(URL(string: "https://\(host)/v1"))
      #expect(ServerExposure(url: url) == .tunneled, "\(host)")
    }
  }

  @Test("an ordinary HTTPS host stays encrypted")
  func anOrdinaryHostIsNotBadged() throws {
    for host in ["api.anthropic.com", "models.example.com", "trycloudflare.com.example.com"] {
      let url = try #require(URL(string: "https://\(host)/v1"))
      #expect(ServerExposure(url: url) == .encrypted, "\(host)")
    }
  }

  @Test("a lookalike domain is not a tunnel")
  func aLookalikeIsNotATunnel() throws {
    for host in ["nottrycloudflare.com", "myngrok.io", "evil-loca.lt"] {
      let url = try #require(URL(string: "https://\(host)/v1"))
      #expect(ServerExposure(url: url) == .encrypted, "\(host)")
    }
  }

  @Test("a tailnet host over HTTPS is encrypted, not tunneled")
  func aTailnetHostIsNotBadged() throws {
    let url = try #require(URL(string: "https://mac.tail1234.ts.net:1234/v1"))
    #expect(ServerExposure(url: url) == .encrypted)
    #expect(ServerExposure(url: url).warning == nil, "the recommended setup is not warned about")
  }

  @Test("a tunnel warns and is still allowed to send")
  func aTunnelWarnsWithoutRefusing() throws {
    let url = try #require(URL(string: "https://x.trycloudflare.com/v1"))
    let exposure = ServerExposure(url: url)
    #expect(exposure.warning != nil, "the person is told")
    #expect(!exposure.isRisky, "and the request is not refused")
    #expect(throws: Never.self) {
      try WhelkURLSession.refuseUnsafeTransport(URLRequest(url: url))
    }
  }
}
