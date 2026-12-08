import XCTest

final class CrossDeviceSyncUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testSyncSectionStaysVisibleWithNoWhelkServer() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    if !app.buttons["Settings"].firstMatch.exists {
      app.navigationBars.buttons.element(boundBy: 0).tap()
    }
    XCTAssertTrue(
      app.openSettingsCategory("devices"),
      "Settings should open and the Devices category should be reachable")

    let note = app.staticTexts["sync-needs-server"]
    let toggle = app.switches["sync-toggle"]
    var found = false
    for _ in 0..<16 {
      if note.exists || toggle.exists {
        found = true
        break
      }
      app.swipeUp()
    }
    XCTAssertTrue(
      found,
      "The cross-device sync section must stay visible with no Whelk Server, not hide itself")
    XCTAssertTrue(
      note.exists,
      "With no Whelk Server the section must explain that sync needs a server")
    XCTAssertFalse(
      app.buttons["sync-link-button"].exists,
      "With no Whelk Server the link flow must not be offered")
  }
}
