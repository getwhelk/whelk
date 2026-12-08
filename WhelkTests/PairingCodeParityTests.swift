import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Pairing code parity")
struct PairingCodeParityTests {
  private func cases() throws -> [(description: String, code: String)] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/pairing/codes.tsv")
    return try String(contentsOf: url, encoding: .utf8)
      .split(separator: "\n")
      .filter { !$0.hasPrefix("#") && $0.contains("\t") }
      .map { line in
        let parts = line.split(separator: "\t", maxSplits: 1)
        return (String(parts[0]), String(parts[1]))
      }
  }

  @Test("every shared code decodes in the core")
  func everySharedCodeDecodesInTheCore() throws {
    let all = try cases()
    #expect(all.count == 6, "the shared pairing fixture changed; update both suites")

    for (description, code) in all {
      let out = decodePairingCode(raw: code)
      let decoded = try #require(
        out.code, "\(description): refused with \(String(describing: out.problem))")
      #expect(!decoded.servers.isEmpty, "\(description): decoded to no servers")
      for server in decoded.servers {
        #expect(!server.urls.isEmpty, "\(description): a server with no address")
        #expect(server.kind != nil, "\(description): a server with no kind")
      }
    }
  }

  @Test("the core and PairingBlob agree about every version-1 code")
  func theTwoDecodersAgree() throws {
    for (description, code) in try cases() {
      let fromCore = try #require(decodePairingCode(raw: code).code)
      guard fromCore.version == 1 else { continue }

      let fromSwift = try PairingBlob.decode(from: code)
      #expect(fromCore.servers.count == 1, "\(description): a v1 code is one server")
      let server = fromCore.servers[0]

      #expect(server.name == fromSwift.name, "\(description): name")
      #expect(server.token == fromSwift.token, "\(description): token")
      #expect(
        server.urls == fromSwift.resolvedURLs.map(\.absoluteString),
        "\(description): addresses, after both filtered them"
      )
      let swiftKind = try fromSwift.serverKind.get()
      #expect(server.kind == swiftKind.rawValue, "\(description): kind")
    }
  }

  @Test("a kind the core accepts and this build lacks is never coerced")
  func anUnknownKindIsNeverCoerced() throws {
    let coreKinds = serverKinds() + ["openai"]
    let unmapped = coreKinds.filter { ServerKind(rawValue: $0) == nil }
    #expect(
      unmapped == ["openai"],
      "The core's kinds and ServerKind have drifted (unmapped: \(unmapped)). Add the case, or make sure the pairing apply loop names them as unsupported. It must never fall back to a default kind, because that arms the wrong backend."
    )

    #expect(ServerKind.forPairing(wire: nil) == .whelkHub, "absent means a Whelk Server")
    for wire in unmapped {
      #expect(
        ServerKind.forPairing(wire: wire) == nil,
        "a kind this build lacks must be refused, never coerced to a default"
      )
    }
    #expect(ServerKind.forPairing(wire: "openai_compat") == .openAICompat)
    #expect(ServerKind.forPairing(wire: "opencode") == .opencode)
  }

  @Test("a roster code carries presets, with the author's attestation intact")
  func aCodeCarriesPresets() throws {
    let servers = [
      RosterEntry(
        name: "Studio", urls: ["http://mac-studio.local:7777"], token: nil,
        kind: "whelk_daemon", workspace: nil, deviceKey: nil)
    ]
    let preset = stampPreset(
      preset: WhelkCore.SharedPreset(
        version: 1,
        name: "Reviewer",
        systemPrompt: "Review code. Be terse.",
        modelId: nil,
        connectorIds: [],
        author: "Acme",
        exportedAt: 1_700_000_000,
        origin: nil,
        fingerprint: nil,
        signedBy: nil,
        signature: nil
      ),
      origin: .handMade
    )
    let out = encodePairingCode(
      servers: servers, label: "Acme", policy: nil, presets: [preset], overlay: nil)
    let url = try #require(out.url, "the code should have been written")

    let code = try #require(decodePairingCode(raw: url).code, "the core refused its own code")
    #expect(code.presets.count == 1)
    #expect(code.presets.first?.name == "Reviewer")
    #expect(code.presets.first?.fingerprint == preset.fingerprint)
  }

  @Test("a code carrying no presets decodes to an empty library")
  func aCodeWithoutPresets() throws {
    let servers = [
      RosterEntry(
        name: "Studio", urls: ["http://mac-studio.local:7777"], token: nil,
        kind: "whelk_daemon", workspace: nil, deviceKey: nil)
    ]
    let out = encodePairingCode(
      servers: servers, label: nil, policy: nil, presets: [], overlay: nil)
    let url = try #require(out.url)
    #expect(!url.contains("presets"))
    #expect(try #require(decodePairingCode(raw: url).code).presets.isEmpty)
  }

  @Test("ServerKind.isChatBackend matches the core classification for every kind")
  func serverKindChatBackendMatchesTheCore() throws {
    for kind in ServerKind.allCases {
      #expect(
        kind.isChatBackend == serverKindIsChatBackend(kind: kind.rawValue),
        "\(kind.rawValue): Swift ServerKind.isChatBackend and the core disagree"
      )
    }
  }

}
