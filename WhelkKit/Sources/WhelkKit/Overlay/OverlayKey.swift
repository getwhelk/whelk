import Foundation

#if canImport(Security)
  import Security
#endif

public enum OverlayKey {
  public static let account = "whelk.overlay.key"
  public static let deviceAccount = "whelk.overlay.device"

  public static func loadOrCreate(in store: any SecretStore) throws -> String {
    if let existing = try store.secret(for: account), !existing.isEmpty {
      return existing
    }
    let key = try generate()
    try store.setSecret(key, for: account)
    return key
  }

  public static func forget(in store: any SecretStore) throws {
    try store.setSecret(nil, for: account)
  }

  public static func deviceIdentifier(in store: any SecretStore) throws -> String {
    if let existing = try store.secret(for: deviceAccount), !existing.isEmpty {
      return existing
    }
    let minted = UUID().uuidString
    try store.setSecret(minted, for: deviceAccount)
    return minted
  }

  public static func generate() throws -> String {
    var bytes = [UInt8](repeating: 0, count: 32)
    #if canImport(Security)
      let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
      guard status == errSecSuccess else {
        throw DatabaseKeyError.randomnessUnavailable
      }
    #else
      var generator = SystemRandomNumberGenerator()
      for index in bytes.indices {
        bytes[index] = UInt8.random(in: .min ... .max, using: &generator)
      }
    #endif
    return Data(bytes).base64EncodedString()
  }
}
