import XCTest

final class PresetsInSettingsUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testPresetsLiveInSettings() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
    ]
    app.launchAndSettle()

    let settings = app.buttons["Settings"].firstMatch
    XCTAssertTrue(settings.waitForExistence(timeout: 10), "Settings is reachable")
    settings.tap()

    let presets = app.buttons["settings-category-presets"].firstMatch
    XCTAssertTrue(
      presets.waitForExistence(timeout: 10),
      "Presets is a category in Settings, not a separate toolbar modal (WHK-1730)")
    presets.tap()

    let add = app.buttons["Add Preset"].firstMatch
    XCTAssertTrue(
      add.waitForExistence(timeout: 10),
      "The preset list and its add control show inside Settings")
  }
}
