import Foundation

public struct SeatClock: @unchecked Sendable {
  private let keychain: SeatStore
  private let defaults: UserDefaults
  private let legacyKey = "app.whelk.seat-highwater"

  public init(keychain: SeatStore = SeatStore(), defaults: UserDefaults = .standard) {
    self.keychain = keychain
    self.defaults = defaults
  }

  public func highWater() -> Int64 {
    let kept = (try? keychain.highWater()) ?? 0
    let legacy = (defaults.object(forKey: legacyKey) as? NSNumber)?.int64Value ?? 0
    return max(kept, legacy)
  }

  public func store(_ mark: Int64) {
    guard (try? keychain.setHighWater(mark)) != nil else { return }
    defaults.removeObject(forKey: legacyKey)
  }
}
