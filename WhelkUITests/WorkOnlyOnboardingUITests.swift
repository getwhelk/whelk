import XCTest

final class WorkOnlyOnboardingUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  private func launchedOnTheAnswerStep() -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset"]
    app.launchAndSettle()
    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run should open on the one setup flow"
    )
    app.buttons["Continue"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Choose how Whelk answers"].firstMatch.waitForExistence(timeout: 10),
      "The welcome should lead to the answer step"
    )
    return app
  }

  @MainActor
  func testAgentURLAloneReachesTheApp() throws {
    let app = launchedOnTheAnswerStep()

    let disclosure = app.buttons["Enter an agent address (opencode)"].firstMatch
    let disclosureText = app.staticTexts["Enter an agent address (opencode)"].firstMatch
    if disclosure.waitForExistence(timeout: 5) {
      disclosure.tap()
    } else {
      XCTAssertTrue(
        disclosureText.waitForExistence(timeout: 2),
        "The flow should offer a manual agent-server entry"
      )
      disclosureText.tap()
    }

    let agentField = app.descendants(matching: .any)["setup-agent-url-field"].firstMatch
    XCTAssertTrue(
      agentField.waitForExistence(timeout: 5), "The flow should offer an agent-server path")
    // On a device with an on-device model, the answer step is long, so the
    // disclosure opens the field at the very bottom, clipped by the scroll
    // edge. Scroll it fully into view before the field takes focus.
    app.scrollViews.firstMatch.swipeUp()
    agentField.typeExactlyOnOneLine("http://127.0.0.1:44999", in: app)
    agentField.typeText("\n")

    XCTAssertTrue(
      app.buttons["projects-button"].firstMatch.waitForExistence(timeout: 10),
      "An agent server alone should be enough to reach the app"
    )
    XCTAssertFalse(
      app.staticTexts["Choose how Whelk answers"].exists,
      "The setup flow should be gone once an agent server is configured"
    )
  }

  @MainActor
  func testNoServerLandsInTheAppWhereServerIsOffered() throws {
    let app = XCUIApplication.launchedPastSetupFlow()

    XCTAssertTrue(
      app.chatComposer.waitForExistence(timeout: 10),
      "Finishing with no server lands in a first-run chat, not on a second onboarding screen"
    )
    XCTAssertFalse(
      app.staticTexts["Your private AI"].exists,
      "The one setup flow is finished, so its welcome is gone"
    )
  }
}
