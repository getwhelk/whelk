import Foundation
import Testing

@testable import WhelkKit

private struct RefusingSecrets: SecretStore, @unchecked Sendable {
  func secret(for key: String) throws -> String? { nil }
  func setSecret(_ value: String?, for key: String) throws {
    throw NSError(domain: "test.keychain", code: -1)
  }
}

@Suite("Seat clock")
struct SeatClockTests {
  private let legacyKey = "app.whelk.seat-highwater"

  private func fixture() -> (clock: SeatClock, defaults: UserDefaults, store: SeatStore) {
    let defaults = UserDefaults(suiteName: "seat-clock-\(UUID().uuidString)")!
    let store = SeatStore(secrets: InMemorySecretStore())
    return (SeatClock(keychain: store, defaults: defaults), defaults, store)
  }

  @Test("an unset clock reads zero")
  func startsAtZero() {
    #expect(fixture().clock.highWater() == 0)
  }

  @Test("a stored mark reads back from the keychain, not user defaults")
  func storeRoundTrips() throws {
    let (clock, defaults, store) = fixture()
    clock.store(1_000)
    #expect(clock.highWater() == 1_000)
    #expect(try store.highWater() == 1_000)
    #expect(defaults.object(forKey: legacyKey) == nil)
  }

  @Test("the clock stores exactly what it is given")
  func storesExactly() {
    let (clock, _, _) = fixture()
    clock.store(2_000)
    clock.store(3_000)
    #expect(clock.highWater() == 3_000)
  }

  @Test("it holds a value beyond a 32-bit range")
  func holdsLargeValue() {
    let (clock, _, _) = fixture()
    let far: Int64 = 4_294_967_296
    clock.store(far)
    #expect(clock.highWater() == far)
  }

  @Test("a legacy user-defaults mark is honored, then migrated into the keychain")
  func migratesLegacyMark() throws {
    let (clock, defaults, store) = fixture()
    defaults.set(NSNumber(value: 5_000), forKey: legacyKey)
    #expect(clock.highWater() == 5_000)
    clock.store(6_000)
    #expect(try store.highWater() == 6_000)
    #expect(defaults.object(forKey: legacyKey) == nil, "the legacy mark is cleared once migrated")
    #expect(clock.highWater() == 6_000)
  }

  @Test("the mark survives a user-defaults reset because it lives in the keychain")
  func survivesDefaultsReset() {
    let (clock, defaults, store) = fixture()
    clock.store(7_000)
    for key in defaults.dictionaryRepresentation().keys { defaults.removeObject(forKey: key) }
    #expect(SeatClock(keychain: store, defaults: defaults).highWater() == 7_000)
  }

  @Test("a failed keychain write keeps the legacy mark rather than dropping to zero")
  func failedWriteKeepsLegacy() {
    let defaults = UserDefaults(suiteName: "seat-clock-\(UUID().uuidString)")!
    defaults.set(NSNumber(value: 8_000), forKey: legacyKey)
    let clock = SeatClock(keychain: SeatStore(secrets: RefusingSecrets()), defaults: defaults)
    clock.store(9_000)
    #expect(
      defaults.object(forKey: legacyKey) != nil,
      "the legacy mark is not cleared before the write lands")
    #expect(clock.highWater() == 8_000, "the floor holds at the old value, never zero")
  }
}
