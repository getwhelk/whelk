import Foundation

#if canImport(Security)
  import Security
#endif

public enum OverlayKeychain {
  public static let accessGroup = "app.whelk.overlay"
  static let service = "app.whelk.overlay"
  static let account = "wireguard-private-key"

  #if canImport(Security)
    static func baseQuery() -> [String: Any] {
      [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: account,
        kSecAttrAccessGroup as String: accessGroup,
        kSecUseDataProtectionKeychain as String: true,
      ]
    }

    public static func store(_ key: String) throws -> Data {
      SecItemDelete(baseQuery() as CFDictionary)
      var query = baseQuery()
      query[kSecValueData as String] = Data(key.utf8)
      query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
      query[kSecReturnPersistentRef as String] = true
      var result: CFTypeRef?
      let status = SecItemAdd(query as CFDictionary, &result)
      guard status == errSecSuccess, let reference = result as? Data else {
        throw SecretStoreError.keychain(status)
      }
      return reference
    }

    public static func remove() throws {
      let status = SecItemDelete(baseQuery() as CFDictionary)
      guard status == errSecSuccess || status == errSecItemNotFound else {
        throw SecretStoreError.keychain(status)
      }
    }
  #else
    public static func store(_ key: String) throws -> Data { Data() }
    public static func remove() throws {}
  #endif
}
