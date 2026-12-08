import Foundation
import Security
import Testing

@testable import WhelkKit

private let dataProtectionKeychainWorks: Bool = {
  let query: [String: Any] = [
    kSecClass as String: kSecClassGenericPassword,
    kSecAttrService as String: "app.whelk.tests.probe",
    kSecAttrAccount as String: "probe-\(UUID().uuidString)",
    kSecUseDataProtectionKeychain as String: true,
    kSecValueData as String: Data("probe".utf8),
    kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlock,
  ]
  guard SecItemAdd(query as CFDictionary, nil) == errSecSuccess else { return false }
  SecItemDelete(query as CFDictionary)
  return true
}()

@Suite("Keychain items written by an older build", .enabled(if: dataProtectionKeychainWorks))
struct KeychainAccessibilityTests {
  private let service = "app.whelk.tests.accessibility"

  private func removeAll(account: String) {
    SecItemDelete(
      [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: account,
        kSecUseDataProtectionKeychain as String: true,
      ] as CFDictionary)
  }

  private func writeBackupMigratable(account: String, value: String) -> OSStatus {
    SecItemAdd(
      [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: account,
        kSecUseDataProtectionKeychain as String: true,
        kSecValueData as String: Data(value.utf8),
        kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlock,
      ] as CFDictionary, nil)
  }

  private func accessibility(of account: String) -> String? {
    var result: CFTypeRef?
    let status = SecItemCopyMatching(
      [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: account,
        kSecUseDataProtectionKeychain as String: true,
        kSecReturnAttributes as String: true,
        kSecMatchLimit as String: kSecMatchLimitOne,
      ] as CFDictionary, &result)
    guard status == errSecSuccess, let item = result as? [String: Any] else { return nil }
    return item[kSecAttrAccessible as String] as? String
  }

  @Test("are moved off the backup-migratable class the first time they are read")
  func readUpgradesAnOldItem() throws {
    let account = "old-\(UUID().uuidString)"
    defer { removeAll(account: account) }
    let written = writeBackupMigratable(account: account, value: "an-ssh-key")
    try #require(written == errSecSuccess, "the test needs a usable keychain")
    #expect(accessibility(of: account) == (kSecAttrAccessibleAfterFirstUnlock as String))

    let store = KeychainSecretStore(service: service)
    #expect(try store.secret(for: account) == "an-ssh-key")
    #expect(
      accessibility(of: account) == (kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String))
  }

  @Test("a store that wants backup migration does not move them")
  func migratingStoreLeavesThemAlone() throws {
    let account = "keep-\(UUID().uuidString)"
    defer { removeAll(account: account) }
    try #require(writeBackupMigratable(account: account, value: "v") == errSecSuccess)

    let store = KeychainSecretStore(service: service, migratesToNewDevices: true)
    #expect(try store.secret(for: account) == "v")
    #expect(accessibility(of: account) == (kSecAttrAccessibleAfterFirstUnlock as String))
  }

  @Test("a fresh write is this-device-only from the start")
  func freshWriteIsThisDeviceOnly() throws {
    let account = "new-\(UUID().uuidString)"
    defer { removeAll(account: account) }
    let store = KeychainSecretStore(service: service)
    try store.setSecret("fresh", for: account)
    #expect(
      accessibility(of: account) == (kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String))
  }
}
