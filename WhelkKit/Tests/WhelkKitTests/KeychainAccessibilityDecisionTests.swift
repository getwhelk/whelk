import Foundation
import Security
import Testing

@testable import WhelkKit

@Suite("Which keychain class a secret belongs on")
struct KeychainAccessibilityDecisionTests {
  private let onThisDevice = KeychainSecretStore(service: "test")
  private let migrating = KeychainSecretStore(service: "test", migratesToNewDevices: true)

  private let backupMigratable = kSecAttrAccessibleAfterFirstUnlock as String
  private let thisDeviceOnly = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String

  @Test("an item from an older build is on the wrong class and is moved")
  func oldItemNeedsUpgrade() {
    #expect(onThisDevice.needsUpgrade(from: backupMigratable))
  }

  @Test("an item already on this store's class is left alone")
  func correctItemIsNotTouched() {
    #expect(!onThisDevice.needsUpgrade(from: thisDeviceOnly))
  }

  @Test("a store that wants backup migration keeps a migratable item")
  func migratingStoreKeepsItsClass() {
    #expect(!migrating.needsUpgrade(from: backupMigratable))
    #expect(migrating.needsUpgrade(from: thisDeviceOnly))
  }

  @Test("an unrecognized class is treated as wrong")
  func unknownClassIsWrong() {
    #expect(onThisDevice.needsUpgrade(from: kSecAttrAccessibleWhenUnlocked as String))
  }
}
