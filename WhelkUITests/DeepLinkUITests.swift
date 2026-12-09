import XCTest

final class DeepLinkUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  private func launched() -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", "http://127.0.0.1:9",
      "-whelk-seed-model", "deep-link-model",
    ]
    app.launchAndSettle()
    XCTAssertTrue(app.descendants(matching: .any)["Whelk"].firstMatch.waitForExistence(timeout: 10))
    return app
  }

  @MainActor
  private func open(_ link: String) {
    XCUIDevice.shared.system.open(URL(string: link)!)
    let confirm = XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons["Open"]
    if confirm.waitForExistence(timeout: 5) { confirm.tap() }
  }

  @MainActor
  func testNewChatLinkFillsTheComposerAndSendsNothing() throws {
    let app = launched()
    open("whelk://new?text=Plan%20a%20trip%20to%20Lisbon")

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 10), "whelk://new opens a chat")
    XCTAssertEqual(composer.value as? String, "Plan a trip to Lisbon")
    XCTAssertFalse(
      app.staticTexts["Plan a trip to Lisbon"].waitForExistence(timeout: 2),
      "the link fills the composer and never sends")
  }

  @MainActor
  func testSettingsLinkOpensItsSection() throws {
    let app = launched()
    open("whelk://settings/privacy")

    let usage = app.buttons["usage-button"].firstMatch
    XCTAssertTrue(
      usage.waitForExistence(timeout: 10),
      "whelk://settings/privacy opens the Privacy & Data section")
    XCTAssertTrue(usage.isHittable, "the Privacy & Data section is in view")
  }

  @MainActor
  func testAnUnknownLinkOpensNothing() throws {
    let app = launched()
    open("whelk://send?text=hi")

    sleep(2)
    XCTAssertTrue(app.staticTexts["No Chats"].exists, "an unknown link opens no chat")
    XCTAssertFalse(app.descendants(matching: .any)["settings-version"].exists)
  }
}
