import Foundation
import Testing

@testable import WhelkKit

@Suite("Units header")
struct UnitsHeaderTests {
  /// An isolated store, so a parallel suite that touches the shared
  /// `UserDefaults.standard` cannot race this test's override (WHK-1824).
  private func withStore(_ value: String?, _ body: (UserDefaults) -> Void) {
    let name = "UnitsHeaderTests-\(UUID().uuidString)"
    let store = UserDefaults(suiteName: name)!
    defer { store.removePersistentDomain(forName: name) }
    if let value {
      store.set(value, forKey: WireUnits.settingKey)
    }
    body(store)
  }

  @Test("an explicit override is sent verbatim")
  func explicitOverrideIsSent() {
    withStore("imperial") { store in
      #expect(WireUnits.headerValue(defaults: store) == "imperial")
    }
    withStore("metric") { store in
      #expect(WireUnits.headerValue(defaults: store) == "metric")
    }
  }

  @Test("with no override the header is a concrete system, never system")
  func noOverrideResolvesToConcrete() {
    withStore(nil) { store in
      let value = WireUnits.headerValue(defaults: store)
      #expect(value == "metric" || value == "imperial")
    }
  }
}
