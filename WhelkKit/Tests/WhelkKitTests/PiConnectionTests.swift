import Foundation
import Testing

@testable import WhelkKit

@Suite("pi connection")
struct PiConnectionTests {

  @Test("round-trips through the ssh:// URL used as the agentHost binding")
  func roundTrip() {
    let conn = PiConnection(username: "me", host: "gpu-box.local", port: 22)
    #expect(conn.urlString == "ssh://me@gpu-box.local:22")
    #expect(PiConnection(urlString: conn.urlString) == conn)
  }

  @Test("a missing port defaults to 22")
  func defaultPort() {
    let conn = PiConnection(urlString: "ssh://me@gpu-box.local")
    #expect(conn == PiConnection(username: "me", host: "gpu-box.local", port: 22))
  }

  @Test("a custom port is preserved")
  func customPort() {
    let conn = PiConnection(urlString: "ssh://me@10.0.0.5:2222")
    #expect(conn?.port == 2222)
    #expect(conn?.host == "10.0.0.5")
  }

  @Test(
    "non-ssh scheme, missing user, and missing host are all rejected",
    arguments: [
      "http://me@gpu-box.local",
      "ssh://gpu-box.local",
      "ssh://me@",
      "gpu-box.local:22",
    ]
  )
  func rejectsInvalid(urlString: String) {
    #expect(PiConnection(urlString: urlString) == nil)
  }

  @Test("keychainTag is stable per host and independent of workspace")
  func keychainTag() {
    let conn = PiConnection(username: "me", host: "gpu-box.local", port: 2222)
    #expect(conn.keychainTag == "me@gpu-box.local:2222")
  }

  @Test("the pi harness raw value round-trips for the binding")
  func harnessRawValue() {
    #expect(AgentHarness.pi.rawValue == "pi")
    #expect(AgentHarness(rawValue: "pi") == .pi)
    #expect(AgentHarness.allCases.contains(.pi))
  }
}
