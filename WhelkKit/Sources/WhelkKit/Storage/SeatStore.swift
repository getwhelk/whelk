import Foundation

public struct SeatStore: Sendable {
  public static let service = "app.whelk.seat"
  private static let leaseAccount = "lease"
  private static let licenseAccount = "license"
  private static let issuerAccount = "issuer"
  private static let serverAccount = "server"
  private static let deviceKeyAccount = "device-key"
  private static let highWaterAccount = "highwater"

  private let secrets: any SecretStore

  public init(
    secrets: any SecretStore = KeychainSecretStore(
      service: SeatStore.service, migratesToNewDevices: true
    )
  ) {
    self.secrets = secrets
  }

  public func lease() throws -> String? {
    try secrets.secret(for: Self.leaseAccount)
  }

  public func license() throws -> String? {
    try secrets.secret(for: Self.licenseAccount)
  }

  public func setLease(_ token: String?) throws {
    try secrets.setSecret(normalized(token), for: Self.leaseAccount)
  }

  public func setLicense(_ token: String?) throws {
    try secrets.setSecret(normalized(token), for: Self.licenseAccount)
  }

  public func store(license: String?, lease: String?) throws {
    try setLicense(license)
    try setLease(lease)
  }

  public func issuer() throws -> String? {
    try secrets.secret(for: Self.issuerAccount)
  }

  public func setIssuer(_ url: String?) throws {
    try secrets.setSecret(normalized(url), for: Self.issuerAccount)
  }

  public func server() throws -> String? {
    try secrets.secret(for: Self.serverAccount)
  }

  public func setServer(_ id: String?) throws {
    try secrets.setSecret(normalized(id), for: Self.serverAccount)
  }

  public func deviceKey() throws -> String? {
    try secrets.secret(for: Self.deviceKeyAccount)
  }

  public func setDeviceKey(_ key: String?) throws {
    try secrets.setSecret(normalized(key), for: Self.deviceKeyAccount)
  }

  public func highWater() throws -> Int64 {
    guard let raw = try secrets.secret(for: Self.highWaterAccount), let mark = Int64(raw) else {
      return 0
    }
    return mark
  }

  public func setHighWater(_ mark: Int64) throws {
    try secrets.setSecret(String(mark), for: Self.highWaterAccount)
  }

  public func clear() throws {
    try secrets.setSecret(nil, for: Self.leaseAccount)
    try secrets.setSecret(nil, for: Self.licenseAccount)
    try secrets.setSecret(nil, for: Self.issuerAccount)
    try secrets.setSecret(nil, for: Self.serverAccount)
    try secrets.setSecret(nil, for: Self.deviceKeyAccount)
    try secrets.setSecret(nil, for: Self.highWaterAccount)
  }

  public static func purgeLegacyLicense() {
    try? KeychainSecretStore(service: "app.whelk.license").setSecret(nil, for: "teams")
  }

  private func normalized(_ token: String?) -> String? {
    let trimmed = token?.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed?.isEmpty == true ? nil : trimmed
  }
}
