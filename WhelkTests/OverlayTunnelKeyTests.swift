import Foundation
import Testing

@testable import Whelk

@Suite("Overlay tunnel keys")
@MainActor
struct OverlayTunnelKeyTests {
  @Test("What the app writes is what the tunnel reads")
  func theAppWritesEveryKeyTheTunnelRequires() {
    let written = OverlayManager.providerConfiguration(
      address: "100.64.0.9/32",
      serverPublicKey: "p",
      serverEndpoint: "hub.example:51820",
      prefix: "100.64.0.0/10",
      allowedIPs: "100.64.0.0/10"
    )
    for key in OverlayTunnelKey.required {
      #expect(written[key] != nil, "the app never writes `\(key)`, which the tunnel requires")
    }
    #expect(written[OverlayTunnelKey.prefix] == "100.64.0.0/10")
    #expect(
      written[OverlayTunnelKey.privateKey] == nil,
      "the private key travels as a keychain reference, not in the preferences")
    #expect(written.count == 5, "nothing the tunnel does not read rides along")
  }
}
