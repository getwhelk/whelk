import Testing
import WhelkCore

@testable import Whelk

@Suite("licenses")
struct LicensesParityTests {
  @Test("the app reads the one licensing text whelk-core carries")
  func licensesComeFromTheCore() {
    #expect(licensingAppLicense().contains("Business Source License 1.1"))
    #expect(licensingPlatformLicense().contains("Apache License 2.0"))
    #expect(licensingCopyright().contains("Grazier Ventures"))
  }

  @Test("the notices carry the attributions and every license text")
  func noticesAreComplete() {
    let notices = thirdPartyNotices()
    #expect(notices.hasPrefix("# Third-party software notices"))
    for name in ["Apache-2.0", "MIT", "MPL-2.0", "OFL-1.1"] {
      #expect(notices.contains("## \(name)\n"), "\(name) is missing")
    }
  }
}
