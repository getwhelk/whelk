import Foundation
import Testing

@testable import WhelkKit

@Suite("Agent connect timeouts")
struct AgentConnectTimeoutTests {
  private var deadURL: URL { URL(string: "http://127.0.0.1:9")! }

  // The mint must fail as unreachable and name its own bound. A wall-clock
  // check here only measured how long the simulator stalled. ConnectivityWaitTests
  // proves that a wait past the bound cancels the task.
  private func expectUnreachableWithItsBound(_ error: AdapterError?) throws {
    guard case .agentUnreachable(let address, let seconds, _) = try #require(error) else {
      Issue.record("expected agentUnreachable, got \(String(describing: error))")
      return
    }
    #expect(address == "127.0.0.1:9")
    #expect(seconds == 1, "the mint reports the bound it was given")
  }

  @Test("an opencode mint against nothing fails rather than hanging")
  func opencodeMintFails() async throws {
    let error = await #expect(throws: AdapterError.self) {
      _ = try await OpenCodeAdapter.createSession(baseURL: deadURL, timeout: 1)
    }
    try expectUnreachableWithItsBound(error)
  }

  @Test("a server mint against nothing fails rather than hanging")
  func hubMintFails() async throws {
    let error = await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.createSession(
        baseURL: deadURL, workspace: "~/whelk",
        modelEndpoint: "http://127.0.0.1:9", model: "test", timeout: 1
      )
    }
    try expectUnreachableWithItsBound(error)
  }

  @Test("every failure names the address, and only one of them names a wait")
  func copyPerReason() throws {
    for reason in [
      ErrorReason.agentRefused,
      .agentUnknownHost,
      .agentTimedOut,
      .agentNoNetwork,
    ] {
      let message = try #require(
        SessionError.sentence(
          for: reason, arguments: ["address": "127.0.0.1:4096", "seconds": "10"]))
      #expect(
        message.contains("127.0.0.1:4096"),
        "a user with several servers needs to know which one: \(reason)"
      )
      #expect(!message.contains("—"), "no em dashes in user-visible copy")
      #expect(!message.lowercased().contains("model"))
    }

    let timedOut = try #require(
      SessionError.sentence(for: .agentTimedOut, arguments: ["address": "h:1", "seconds": "10"]))
    #expect(timedOut.contains("10"), "the real numbers are the trust signal")

    for immediate in [ErrorReason.agentRefused, .agentUnknownHost] {
      let message = try #require(
        SessionError.sentence(for: immediate, arguments: ["address": "h:1", "seconds": "10"]))
      #expect(
        !message.contains("10 seconds"),
        "\(immediate) fails at once, so naming a wait would be a fiction"
      )
    }
  }

  @Test("a refused connect is classified as the agent, not the network")
  func classifiesRefusedConnect() {
    #expect(
      AdapterError.unreachableReason(URLError(.cannotConnectToHost)) == .refused
    )
    #expect(AdapterError.unreachableReason(URLError(.cannotFindHost)) == .unknownHost)
    #expect(AdapterError.unreachableReason(URLError(.dnsLookupFailed)) == .unknownHost)
    #expect(AdapterError.unreachableReason(URLError(.timedOut)) == .timedOut)
    #expect(AdapterError.unreachableReason(URLError(.notConnectedToInternet)) == .noNetwork)
  }

  @Test("the shipped bound is seconds, not minutes")
  func shippedBound() {
    #expect(OpenCodeAdapter.connectTimeout == 10)
    #expect(WhelkHubAdapter.connectTimeout == 10)
  }

  @Test("host:port is how a server is named")
  func addressFormatting() {
    #expect(URL(string: "http://127.0.0.1:4096")!.hostPortDescription == "127.0.0.1:4096")
    #expect(
      URL(string: "http://mac-studio.local:1234/")!.hostPortDescription == "mac-studio.local:1234")
    #expect(URL(string: "https://example.com")!.hostPortDescription == "example.com")
  }
}
