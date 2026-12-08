import Testing
import WhelkCore

@testable import Whelk

@Suite("Settings deep links open the right category")
struct SettingsCategoryTests {
  @Test("each settings deep link maps to its category")
  func eachDeepLinkMapsToItsCategory() {
    #expect(SettingsCategory(.server) == .whelkServer)
    #expect(SettingsCategory(.sync) == .devices)
    #expect(SettingsCategory(.appearance) == .appearance)
    #expect(SettingsCategory(.privacy) == .dataPrivacy)
  }
}
