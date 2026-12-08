import Foundation
import WhelkCore

public typealias ServerExposure = WhelkCore.ServerExposure

extension ServerExposure {
  public init(url: URL) {
    self = serverExposure(url: url.absoluteString)
  }

  public var isRisky: Bool { self == .exposed || self == .ambiguousHost }

  public var warning: String? {
    switch self {
    case .exposed:
      String(
        localized:
          "Whelk won't send to this server. It is reached over plain HTTP on a public address, so everything sent (prompts, tool output, any API key) would travel unencrypted, on a link that also runs code on that host. Use HTTPS, or reach it over a VPN, Tailscale or your LAN instead.",
        bundle: .module,
        comment: "Warning shown when a configured server is plain HTTP on a public address."
      )
    case .ambiguousHost:
      String(
        localized:
          "Whelk won't send to this server. The address writes the host as a number, so Whelk can't tell whether it stays on your network. Write the host in full, like 192.168.1.50 or mac-studio.local, or use HTTPS.",
        bundle: .module,
        comment:
          "Warning shown when a configured server's host is an integer or hex literal rather than a name or a dotted quad."
      )
    case .tunneled:
      String(
        localized:
          "This server is reached through a public tunnel service, which decrypts everything on its way through. Prompts, tool output and any API key are readable by that service. Tailscale or a VPN reaches the same machine without a third party in the path.",
        bundle: .module,
        comment:
          "Warning shown when a configured server's address belongs to a public tunnel service such as Cloudflare's."
      )
    case .loopback, .privateNetwork, .encrypted:
      nil
    }
  }
}
