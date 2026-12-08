import Foundation
import NetworkExtension
import WhelkKit

enum OverlayStatus: Equatable, Sendable {
  case off
  case joined(address: String, endpoint: String)
  case reported(String)
  case refused(String)
  case needsApproval(String)

  var sentence: String {
    switch self {
    case .off:
      String(
        localized: "Not on a private network. Joining asks your server for an address.",
        comment: "Private network status: this device has not joined one.")
    case .joined(let address, let endpoint):
      String(
        localized: "On, as \(address). This device reaches your server at \(endpoint).",
        comment: "Private network status: joined, naming the address and the server.")
    case .reported(let sentence):
      sentence
    case .refused(let sentence):
      sentence
    case .needsApproval(let sentence):
      sentence
    }
  }
}

@MainActor
final class OverlayManager {
  static let tunnelBundleID = "app.whelk.Whelk.Tunnel"

  static var noIdentity: String {
    String(
      localized:
        "This device has no name of its own for the private network yet, so it did not ask for an address. Unlock the device and try again.",
      comment: "Private network refusal: the device identifier could not be read or stored.")
  }

  static var needsSystemExtensionApproval: String {
    String(
      localized:
        "macOS must allow the Whelk network extension before this device can join. Open System Settings, approve it, then join again.",
      comment: "Private network: the Developer ID build must activate a system extension first.")
  }

  private let enrollment: OverlayEnrollment

  init(enrollment: OverlayEnrollment = OverlayEnrollment()) {
    self.enrollment = enrollment
  }

  func status() async -> OverlayStatus {
    guard let manager = try? await loadManager(), manager.isEnabled,
      manager.connection.status == .connected || manager.connection.status == .connecting,
      let stored = (manager.protocolConfiguration as? NETunnelProviderProtocol)?
        .providerConfiguration,
      let stored_address = stored["address"] as? String,
      let endpoint = stored["server-endpoint"] as? String
    else { return .off }
    let address = stored_address.split(separator: "/").first.map(String.init) ?? stored_address
    return .joined(address: address, endpoint: endpoint)
  }

  func join(
    server: ServerConfig, token: String?, deviceID: String, privateKey: String,
    pinnedTo invite: OverlayInvite? = nil
  ) async -> OverlayStatus {
    #if canImport(SystemExtensions) && DIRECT_BUILD
      switch await SystemExtensionActivator().activate(identifier: Self.tunnelBundleID) {
      case .activated:
        break
      case .needsApproval:
        return .needsApproval(Self.needsSystemExtensionApproval)
      case .failed(let sentence):
        return .refused(sentence)
      }
    #endif

    let publicKey: String
    do {
      publicKey = try overlayPublicKeyFor(privateKey: privateKey)
    } catch {
      return .refused(
        String(
          localized:
            "This device's private network key cannot be read, so it published nothing. Leaving the private network and joining again mints a new one.",
          comment: "Private network refusal: the stored key is unreadable."))
    }

    let answer: OverlayEnrollment.Answer
    do {
      answer = try await enrollment.enroll(
        baseURL: server.baseURL, token: token, deviceID: deviceID, publicKey: publicKey)
    } catch let error as OverlayEnrollment.Refusal {
      return .refused(error.sentence)
    } catch {
      return .refused(
        String(
          localized:
            "The server could not be asked to join the private network. Is it still reachable?",
          comment: "Private network refusal: the server did not answer."))
    }

    if let invite, invite.publicKey != answer.serverPublicKey {
      return .refused(
        String(
          localized:
            "The server answered with a different key than the code named, so this device did not join. The code may be out of date, or it may not be for this server.",
          comment: "Private network refusal: the enrollment answer did not match the scanned code.")
      )
    }

    guard Self.vouchesFor(answer) else {
      return .refused(
        String(
          localized:
            "The server answered with an address, a key or an endpoint this device cannot make sense of, so no tunnel was built. Check that it is running a private network.",
          comment: "Private network refusal: the enrollment answer did not pass validation."))
    }

    do {
      try await install(answer: answer, privateKey: privateKey)
      OverlayInviteStore.keep(
        OverlayInvite(
          endpoint: answer.serverEndpoint, publicKey: answer.serverPublicKey,
          reach: answer.reach))
    } catch {
      try? await enrollment.leave(baseURL: server.baseURL, token: token, deviceID: deviceID)
      if let manager = try? await loadManager() {
        manager.isEnabled = false
        try? await manager.saveToPreferences()
        try? await manager.removeFromPreferences()
      }
      return .refused(
        String(
          localized:
            "The server gave this device an address and the tunnel did not come up, so it left again rather than holding one it cannot use.",
          comment: "Private network refusal: the tunnel would not start."))
    }
    return .joined(address: answer.address, endpoint: answer.serverEndpoint)
  }

  func leave(
    server: ServerConfig, token: String?, deviceID: String, secrets: any SecretStore
  ) async -> OverlayStatus {
    do {
      try await enrollment.leave(baseURL: server.baseURL, token: token, deviceID: deviceID)
    } catch let error as OverlayEnrollment.Refusal {
      return .refused(error.sentence)
    } catch {
      return .refused(
        String(
          localized:
            "The server could not be asked to remove this device, so it is still on the private network. Its key is kept here until it is.",
          comment: "Private network refusal: the server did not answer the leave."))
    }
    if let manager = try? await loadManager() {
      manager.isEnabled = false
      try? await manager.saveToPreferences()
      try? await manager.removeFromPreferences()
    }
    try? OverlayKey.forget(in: secrets)
    try? OverlayKeychain.remove()
    OverlayInviteStore.forget()
    return .off
  }

  static func vouchesFor(_ answer: OverlayEnrollment.Answer) -> Bool {
    overlayAddressIsWellformed(address: answer.address)
      && overlayPublicKeyIsWellformed(key: answer.serverPublicKey)
      && overlayEndpointIsWellformed(endpoint: answer.serverEndpoint)
      && ["solo", "family", "team"].contains(answer.reach)
  }

  static func providerConfiguration(
    address: String,
    serverPublicKey: String,
    serverEndpoint: String,
    prefix: String,
    allowedIPs: String
  ) -> [String: String] {
    [
      OverlayTunnelKey.address: address,
      OverlayTunnelKey.serverPublicKey: serverPublicKey,
      OverlayTunnelKey.serverEndpoint: serverEndpoint,
      OverlayTunnelKey.prefix: prefix,
      OverlayTunnelKey.allowedIPs: allowedIPs,
    ]
  }

  private func install(answer: OverlayEnrollment.Answer, privateKey: String) async throws {
    let manager = (try? await loadManager()) ?? NETunnelProviderManager()
    let configuration = NETunnelProviderProtocol()
    configuration.providerBundleIdentifier = Self.tunnelBundleID
    configuration.serverAddress = answer.serverEndpoint
    configuration.passwordReference = try OverlayKeychain.store(privateKey)
    configuration.providerConfiguration = Self.providerConfiguration(
      address: "\(answer.address)/32",
      serverPublicKey: answer.serverPublicKey,
      serverEndpoint: answer.serverEndpoint,
      prefix: answer.prefix,
      allowedIPs: overlayAllowedIps(reach: overlayReachFromWire(name: answer.reach))
    )
    manager.protocolConfiguration = configuration
    manager.localizedDescription = "Whelk"
    manager.isEnabled = true
    try await manager.saveToPreferences()
    try await manager.loadFromPreferences()
    try manager.connection.startVPNTunnel()
  }

  private func loadManager() async throws -> NETunnelProviderManager? {
    let all = try await NETunnelProviderManager.loadAllFromPreferences()
    return all.first {
      ($0.protocolConfiguration as? NETunnelProviderProtocol)?.providerBundleIdentifier
        == Self.tunnelBundleID
    }
  }
}
