import XCTest

final class SettingsTabsScreenshotCapture: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
    try XCTSkipUnless(
      ProcessInfo.processInfo.environment["WHELK_CAPTURE"] == "1",
      "Settings-tabs capture runs only when asked for (WHELK_CAPTURE=1).")
  }

  @MainActor
  func testCaptureSettingsTabs() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let settings = app.buttons["Settings"].firstMatch
    XCTAssertTrue(settings.waitForExistence(timeout: 15), "Settings should be reachable")
    settings.tap()

    let categories = app.staticTexts["Inference"].firstMatch
    XCTAssertTrue(
      categories.waitForExistence(timeout: 10), "The category list should show after opening")
    pause()
    capture("01-categories", in: app)

    drill(app, "whelkServer", shot: "02-whelk-server")
    drill(app, "inference", shot: "03-inference")
    drill(app, "models", shot: "04-models")
    drill(app, "agents", shot: "05-agents")
    drill(app, "devices", shot: "06-devices")
    drill(app, "dataPrivacy", shot: "07-data-privacy")
    drill(app, "appearance", shot: "08-appearance")
    drill(app, "about", shot: "09-about")
  }

  @MainActor
  private func drill(_ app: XCUIApplication, _ raw: String, shot: String) {
    let row = app.buttons["settings-category-\(raw)"].firstMatch
    guard row.waitForExistence(timeout: 5) else { return }
    row.tap()
    pause()
    capture(shot, in: app)
    let back = app.navigationBars.buttons.element(boundBy: 0)
    if back.exists { back.tap() }
    pause(0.6)
  }

  @MainActor
  private func capture(_ name: String, in app: XCUIApplication) {
    let screenshot = app.screenshot()
    let attachment = XCTAttachment(screenshot: screenshot)
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
    guard let directory = ProcessInfo.processInfo.environment["WHELK_CAPTURE_DIR"] else { return }
    let file = URL(fileURLWithPath: directory).appendingPathComponent("\(name).png")
    try? screenshot.pngRepresentation.write(to: file)
  }

  @MainActor
  private func pause(_ seconds: TimeInterval = 1.0) {
    let done = expectation(description: "pause")
    DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { done.fulfill() }
    wait(for: [done], timeout: seconds + 2)
  }
}
