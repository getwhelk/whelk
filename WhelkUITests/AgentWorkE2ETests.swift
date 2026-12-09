import XCTest

final class AgentWorkE2ETests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testWorkSessionPermissionArcThroughTheUI() throws {
    let env = ProcessInfo.processInfo.environment
    guard let agentURL = env["WHELK_OPENCODE_URL"] else {
      throw XCTSkip("WHELK_OPENCODE_URL not set — Work-surface E2E is opt-in")
    }

    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset", "-agentServerURL", agentURL]
    if let model = env["WHELK_OPENCODE_MODEL"] {
      app.launchArguments += ["-agentModel", model]
    }
    app.launchAndSettle()

    let armEntry = app.buttons["Add a workspace…"].firstMatch
    XCTAssertTrue(
      armEntry.waitForExistence(timeout: 10),
      "Main UI should appear for a Work-only install (agent URL, no chat server)"
    )

    armEntry.tap()
    let armAndGo = app.buttons["arm-and-go-button"].firstMatch
    XCTAssertTrue(
      armAndGo.waitForExistence(timeout: 10), "The arm sheet should present with an Arm & Go button"
    )
    armAndGo.tap()

    let composer = app.chatComposer
    XCTAssertTrue(
      composer.waitForExistence(timeout: 10), "Composer should appear for the Work session")
    composer.tapAndType("Run the shell command `uname -a` and tell me the output.", in: app)
    app.buttons["Send"].firstMatch.tap()

    let banner = app.descendants(matching: .any)["permission-banner"].firstMatch
    XCTAssertTrue(
      banner.waitForExistence(timeout: 120), "Permission banner should appear for the bash ask")
    let allow = app.buttons["Allow once"].firstMatch
    XCTAssertTrue(allow.waitForExistence(timeout: 5))
    allow.tap()

    let reply = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Darwin")
    ).firstMatch
    XCTAssertTrue(
      reply.waitForExistence(timeout: 180), "The uname output should reach the transcript")
    XCTAssertTrue(
      app.buttons["Send"].firstMatch.waitForExistence(timeout: 30), "Composer should recover")
  }
}
