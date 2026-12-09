import XCTest

final class SyncLinkUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testLinkADeviceOpensWithoutClosingSettings() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-shared-server",
    ]
    app.launchAndSettle()

    let settings = app.buttons["Settings"].firstMatch
    XCTAssertTrue(settings.waitForExistence(timeout: 10), "Settings is reachable")
    settings.tap()

    let devices = app.buttons["settings-category-devices"].firstMatch
    XCTAssertTrue(devices.waitForExistence(timeout: 10), "The Devices settings category shows")
    devices.tap()

    let link = app.buttons["sync-link-button"].firstMatch
    XCTAssertTrue(link.waitForExistence(timeout: 10), "The sync Link button shows with a server")
    link.tap()

    let linkFlow = app.buttons["link-show-code"].firstMatch
    XCTAssertTrue(
      linkFlow.waitForExistence(timeout: 10),
      "Tapping Link opens the link flow instead of closing Settings (WHK-1725)")
  }
}
