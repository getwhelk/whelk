import Foundation
import Testing

@testable import WhelkKit

private final class InMemorySecrets: SecretStore, @unchecked Sendable {
  private var values: [String: String] = [:]
  private let lock = NSLock()

  func secret(for key: String) throws -> String? {
    lock.withLock { values[key] }
  }

  func setSecret(_ value: String?, for key: String) throws {
    lock.withLock { values[key] = value }
  }
}

@Suite("Seat storage")
struct SeatStoreTests {
  private func store() -> SeatStore { SeatStore(secrets: InMemorySecrets()) }

  @Test("a lease and a license round-trip apart")
  func roundTrip() throws {
    let store = store()
    #expect(try store.lease() == nil)
    #expect(try store.license() == nil)
    try store.store(license: "org.1.a.b", lease: "lease.1.c.d")
    #expect(try store.license() == "org.1.a.b")
    #expect(try store.lease() == "lease.1.c.d")
  }

  @Test("surrounding whitespace is trimmed, not stored")
  func whitespaceIsTrimmed() throws {
    let store = store()
    try store.setLease("  lease.1.c.d\n")
    try store.setLicense("\torg.1.a.b ")
    #expect(try store.lease() == "lease.1.c.d")
    #expect(try store.license() == "org.1.a.b")
  }

  @Test("blank and nil both remove a token")
  func blankRemoves() throws {
    let store = store()
    try store.store(license: "org.1.a.b", lease: "lease.1.c.d")
    try store.setLease("   ")
    try store.setLicense(nil)
    #expect(try store.lease() == nil)
    #expect(try store.license() == nil)
  }

  @Test("clearing removes the tokens, the issuer and the mark")
  func clearingRemoves() throws {
    let store = store()
    try store.store(license: "org.1.a.b", lease: "lease.1.c.d")
    try store.setIssuer("https://mac-mini.local:41235")
    try store.setHighWater(1_700_000_000)
    try store.clear()
    #expect(try store.lease() == nil)
    #expect(try store.license() == nil)
    #expect(try store.issuer() == nil)
    #expect(try store.highWater() == 0)
  }

  @Test("the issuing server round-trips apart from the tokens")
  func issuerRoundTrips() throws {
    let store = store()
    #expect(try store.issuer() == nil)
    try store.setIssuer("  https://mac-mini.local:41235\n")
    #expect(try store.issuer() == "https://mac-mini.local:41235")
    try store.setIssuer(nil)
    #expect(try store.issuer() == nil)
  }

  @Test("the high-water mark reads back as an integer and defaults to zero")
  func highWaterRoundTrips() throws {
    let store = store()
    #expect(try store.highWater() == 0)
    try store.setHighWater(4_294_967_296)
    #expect(try store.highWater() == 4_294_967_296)
  }

  @Test("a replacement lease keeps the stored license")
  func replaceLeaseKeepsLicense() throws {
    let store = store()
    try store.store(license: "org.1.a.b", lease: "lease.1.c.d")
    try store.setLease("lease.2.e.f")
    #expect(try store.lease() == "lease.2.e.f")
    #expect(try store.license() == "org.1.a.b")
  }

  @Test("the seat tokens migrate to a new device and live apart from the API keys")
  func seatMigrates() {
    let keychain = KeychainSecretStore(service: SeatStore.service, migratesToNewDevices: true)
    #expect(keychain.migratesToNewDevices)
    #expect(keychain.service == "app.whelk.seat")
    #expect(keychain.service != KeychainSecretStore().service)
  }

  @Test("the legacy license item is purged from the Apple keychain")
  func purgesLegacyLicense() throws {
    let legacy = KeychainSecretStore(service: "app.whelk.license")
    guard (try? legacy.setSecret("legacy-teams-license", for: "teams")) != nil else {
      return
    }
    SeatStore.purgeLegacyLicense()
    #expect(try legacy.secret(for: "teams") == nil)
  }
}
