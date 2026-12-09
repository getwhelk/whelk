import XCTest

final class SiteScreenshotCapture: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
    try XCTSkipUnless(
      ProcessInfo.processInfo.environment["WHELK_SITE_CAPTURE"] == "1",
      "Site capture runs only when asked for. See docs/qa.md.")
    #if !os(macOS)
      throw XCTSkip("The marketing captures are macOS, dark, cropped to the window.")
    #endif
  }

  @discardableResult
  private func brought(_ app: XCUIApplication) -> XCUIApplication {
    #if os(macOS)
      app.activate()
      XCTAssertTrue(
        app.wait(for: .runningForeground, timeout: 20),
        "The Mac app should come to the front before the runner drives it")
      if app.windows.firstMatch.waitForExistence(timeout: 20) {
        app.windows.firstMatch.click()
      }
    #endif
    return app
  }

  private func capture(_ name: String, in app: XCUIApplication) {
    let image = app.windows.firstMatch.screenshot()
    let shot = XCTAttachment(screenshot: image)
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }

  private func showsText(_ needle: String, in app: XCUIApplication, timeout: TimeInterval = 30)
    -> Bool
  {
    let byLabel = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS[c] %@", needle)
    ).firstMatch
    if byLabel.waitForExistence(timeout: timeout) { return true }
    let byValue = app.staticTexts.matching(
      NSPredicate(format: "value CONTAINS[c] %@", needle)
    ).firstMatch
    return byValue.waitForExistence(timeout: timeout)
  }

  private func pause(_ seconds: TimeInterval = 1.2) {
    Thread.sleep(forTimeInterval: seconds)
  }

  @MainActor
  private func send(_ app: XCUIApplication, _ prompt: String) {
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 15), "A conversation should offer a composer")
    composer.tapAndType(prompt, in: app)
    let sendButton = app.buttons["Send"].firstMatch
    XCTAssertTrue(sendButton.waitForExistence(timeout: 15), "The composer should offer Send")
    expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: sendButton)
    waitForExpectations(timeout: 15)
    sendButton.tap()
  }

  private func darkFirstRun(windowSize: String) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-appearance", "dark",
      "-whelk-window-size", windowSize,
    ]
    app.launchAndSettle()
    return brought(app)
  }

  private func darkPastSetup(windowSize: String) throws -> XCUIApplication {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-appearance", "dark",
      "-whelk-window-size", windowSize,
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
    ]
    app.launchAndSettle()
    return brought(app)
  }

  @MainActor
  func testCaptureOnboardingDark() throws {
    let app = darkFirstRun(windowSize: "1280x820")

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 20),
      "First run should open on the welcome")
    pause()
    capture("site-01-welcome", in: app)

    app.buttons["Continue"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Connect your Whelk Server"].firstMatch.waitForExistence(timeout: 20),
      "The welcome should lead to the server step")
    pause()
    capture("site-02-server", in: app)

    let discovered = app.buttons["setup-hub-discovered-choice"].firstMatch
    if discovered.waitForExistence(timeout: 5) { discovered.tap() }
    app.buttons["Continue"].firstMatch.tap()
    if app.staticTexts["Add the model servers you run"].firstMatch
      .waitForExistence(timeout: 20)
    {
      pause()
      capture("site-03-providers", in: app)
    }
  }

  @MainActor
  func testCaptureChatDark() throws {
    let app = try darkPastSetup(windowSize: "1280x820")

    app.buttons["New chat"].firstMatch.tap()
    send(app, "What does Whelk keep on my device?")
    XCTAssertTrue(
      showsText("durable asset", in: app, timeout: 90),
      "The mock's canned reply should finish streaming. Is the mock server on 41234?")
    pause(1.5)
    capture("site-04-chat", in: app)
  }

  @MainActor
  func testCaptureArmedDiffDark() throws {
    let env = ProcessInfo.processInfo.environment
    guard let agentURL = env["WHELK_OPENCODE_URL"] else {
      throw XCTSkip("WHELK_OPENCODE_URL not set — the armed capture needs a live agent")
    }
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-appearance", "dark",
      "-whelk-window-size", "1280x900",
      "-agentServerURL", agentURL,
    ]
    if let model = env["WHELK_OPENCODE_MODEL"] {
      app.launchArguments += ["-agentModel", model]
    }
    app.launchAndSettle()
    brought(app)

    let armEntry = app.buttons["Add a workspace…"].firstMatch
    XCTAssertTrue(armEntry.waitForExistence(timeout: 20), "The main UI should offer Arm with agent")
    armEntry.tap()
    let armAndGo = app.buttons["arm-and-go-button"].firstMatch
    XCTAssertTrue(armAndGo.waitForExistence(timeout: 15), "The arm sheet should offer Arm & Go")
    armAndGo.tap()

    let composer = app.chatComposer
    XCTAssertTrue(
      composer.waitForExistence(timeout: 15), "The Work session should offer a composer")
    composer.tapAndType(
      "Append a single line reading 'Hello from a Whelk Work session.' to the end of README.md.",
      in: app)
    app.buttons["Send"].firstMatch.tap()

    let banner = app.descendants(matching: .any)["permission-banner"].firstMatch
    let appeared = banner.waitForExistence(timeout: 180)
    pause(2)
    capture(appeared ? "site-05-armed-diff" : "site-05-armed-state", in: app)
  }

  @MainActor
  func testCaptureSettingsDark() throws {
    let app = try darkPastSetup(windowSize: "1280x820")

    app.typeKey(",", modifierFlags: .command)
    XCTAssertTrue(
      app.staticTexts["Appearance"].firstMatch.waitForExistence(timeout: 15)
        || app.windows.count > 1,
      "Command comma should open the Settings scene")
    pause(1.5)
    capture("site-06-settings", in: app)
  }
}
