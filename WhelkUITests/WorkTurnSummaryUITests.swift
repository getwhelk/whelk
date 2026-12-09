import XCTest

final class WorkTurnSummaryUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testAWorkTurnShowsItsActivityInline() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", "seed-model",
      "-whelk-seed-armed",
      "-whelk-seed-parked",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded work session")
    ).firstMatch
    if seeded.waitForExistence(timeout: 10) {
      seeded.tap()
    }

    let summaries = app.descendants(matching: .any).matching(identifier: "work-turn-summary")
    XCTAssertTrue(
      summaries.firstMatch.waitForExistence(timeout: 10), "A Work turn shows a status header")
    XCTAssertEqual(summaries.count, 2, "Each Work turn shows one status header")
    XCTAssertTrue(
      app.staticTexts["The test waited on a fixed sleep. It now waits for the ready signal."]
        .exists, "The final answer shows in the transcript")
    XCTAssertTrue(
      app.staticTexts["Reading the test first."].waitForExistence(timeout: 5),
      "The tool activity and the narration between tools show inline, not behind a modal")
    XCTAssertTrue(
      app.buttons["Allow once"].firstMatch.exists, "The pending approval is actionable in place")
    keepScreenshot("work-turn-inline")
  }

  @MainActor
  private func keepScreenshot(_ name: String) {
    let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
