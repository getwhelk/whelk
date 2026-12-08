enum OverlayTunnelKey {
  static let privateKey = "private-key"
  static let address = "address"
  static let serverPublicKey = "server-public-key"
  static let serverEndpoint = "server-endpoint"
  static let prefix = "prefix"
  static let allowedIPs = "allowed-ips"
  static let keepaliveSeconds: UInt16 = 25

  static let required: [String] = [
    address, serverPublicKey, serverEndpoint, allowedIPs,
  ]
}
