import NetworkExtension
import WireGuardKit
import os

final class PacketTunnelProvider: NEPacketTunnelProvider {
  private lazy var adapter = WireGuardAdapter(with: self) { level, message in
    Logger(subsystem: "app.whelk.Whelk.Tunnel", category: "wireguard")
      .log("\(level == .error ? "error" : "info", privacy: .public): \(message, privacy: .private)")
  }

  override func startTunnel(
    options: [String: NSObject]?, completionHandler: @escaping (Error?) -> Void
  ) {
    guard let configuration = tunnelConfiguration else {
      completionHandler(TunnelStart.noConfiguration)
      return
    }
    adapter.start(tunnelConfiguration: configuration) { error in
      completionHandler(error)
    }
  }

  override func stopTunnel(
    with reason: NEProviderStopReason, completionHandler: @escaping () -> Void
  ) {
    adapter.stop { _ in completionHandler() }
  }

  private func resolvedPrivateKey(
    _ proto: NETunnelProviderProtocol, _ stored: [String: Any]
  ) -> String? {
    if let reference = proto.passwordReference,
      let key = OverlayKeyReference.privateKey(from: reference)
    {
      return key
    }
    return stored[OverlayTunnelKey.privateKey] as? String
  }

  private var tunnelConfiguration: TunnelConfiguration? {
    guard let proto = protocolConfiguration as? NETunnelProviderProtocol,
      let stored = proto.providerConfiguration,
      let privateKeyText = resolvedPrivateKey(proto, stored),
      let addressText = stored[OverlayTunnelKey.address] as? String,
      let serverKeyText = stored[OverlayTunnelKey.serverPublicKey] as? String,
      let endpointText = stored[OverlayTunnelKey.serverEndpoint] as? String,
      let allowedText = stored[OverlayTunnelKey.allowedIPs] as? String,
      let privateKey = PrivateKey(base64Key: privateKeyText),
      let serverKey = PublicKey(base64Key: serverKeyText),
      let address = IPAddressRange(from: addressText),
      let allowed = IPAddressRange(from: allowedText),
      let endpoint = Endpoint(from: endpointText)
    else { return nil }

    var interface = InterfaceConfiguration(privateKey: privateKey)
    interface.addresses = [address]

    var peer = PeerConfiguration(publicKey: serverKey)
    peer.endpoint = endpoint
    peer.allowedIPs = [allowed]
    peer.persistentKeepAlive = OverlayTunnelKey.keepaliveSeconds

    return TunnelConfiguration(name: "Whelk", interface: interface, peers: [peer])
  }
}

enum TunnelStart: Error {
  case noConfiguration
}
