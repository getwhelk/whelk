import Foundation
import Testing

@testable import Whelk

struct AppIconTests {
  @Test("The mark is the primary icon and Tuck is the alternate the bundle declares")
  func choicesNameTheBundleIcons() {
    #expect(AppIconChoice.mark.alternateIconName == nil)
    #expect(AppIconChoice.tuck.alternateIconName == "Tuck")
  }

  @Test("The installed icon reads back as the choice that set it")
  func installedIconRoundTrips() {
    for choice in AppIconChoice.allCases {
      #expect(AppIconChoice(alternateIconName: choice.alternateIconName) == choice)
    }
    #expect(
      AppIconChoice(alternateIconName: "Retired") == .mark,
      "an icon name this build does not know shows the mark rather than no selection")
  }

  @Test("Each choice applies a distinct icon name, so the installed readback is unambiguous")
  func choicesMapToDistinctNames() {
    let names = AppIconChoice.allCases.map { $0.alternateIconName ?? "" }
    #expect(
      Set(names).count == AppIconChoice.allCases.count,
      "two choices must never share an icon name, or the checkmark cannot show the installed icon")
    #expect(
      AppIconChoice.allCases.filter { $0.alternateIconName == nil } == [.mark],
      "the mark is the only choice with no alternate name, so a nil readback is the mark")
  }

  @Test("The Mac does not offer the Tuck icon, and says why")
  func macStatesTheDivergence() {
    #if os(macOS)
      #expect(!AppIconSwitch.offered)
    #else
      #expect(AppIconSwitch.offered)
    #endif
    #expect(AppIconSwitch.unavailable.contains("Dock"))
    #expect(AppIconSwitch.unavailable.contains("Finder"))
    for copy in [AppIconSwitch.unavailable, AppIconSwitch.footnote] {
      #expect(!copy.contains("\u{2014}"))
    }
  }
}
