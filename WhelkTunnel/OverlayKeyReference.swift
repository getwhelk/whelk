import Foundation
import Security

enum OverlayKeyReference {
  static func privateKey(from reference: Data) -> String? {
    let query: [String: Any] = [
      kSecValuePersistentRef as String: reference,
      kSecReturnData as String: true,
      kSecUseDataProtectionKeychain as String: true,
    ]
    var result: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    guard status == errSecSuccess, let data = result as? Data else { return nil }
    return String(data: data, encoding: .utf8)
  }
}
