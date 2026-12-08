import Foundation

/// The one 32-byte cross-device sync key for this person's devices (WHK-123).
/// Unlike the device key, it is not minted on read: a device gets it by minting
/// (the first in a sync circle) or through the six-digit device link. It seals
/// the segments that move between the person's own devices; the server never
/// holds it.
public enum SyncKey {
  public static let account = "whelk.sync.key"

  /// The stored key hex, or nil when this device has not joined a sync circle.
  public static func load(in store: any SecretStore) throws -> String? {
    guard let existing = try store.secret(for: account), existing.count == 64 else { return nil }
    return existing
  }

  /// Mints a fresh key and stores it. Used by the first device in a circle.
  public static func mint(in store: any SecretStore) throws -> String {
    let key = try DatabaseKey.generate()
    try store.setSecret(key, for: account)
    return key
  }

  /// Stores a key received through the device link.
  public static func save(_ hex: String, in store: any SecretStore) throws {
    try store.setSecret(hex, for: account)
  }

  public static func forget(in store: any SecretStore) throws {
    try store.setSecret(nil, for: account)
  }

  public static func bytes(_ hex: String) -> [UInt8]? {
    DeviceKey.bytes(hex)
  }
}
