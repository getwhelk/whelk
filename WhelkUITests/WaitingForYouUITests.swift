import XCTest

final class WaitingForYouUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testAParkedApprovalIsAnsweredFromTheList() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-armed",
      "-whelk-seed-parked",
    ]
    app.launchAndSettle()

    let entry = app.buttons["waiting-entry"].firstMatch
    let row = app.buttons["waiting-row"].firstMatch
    if entry.waitForExistence(timeout: 10) {
      XCTAssertTrue(entry.label.contains("1"), "The entry counts the one parked approval")
      entry.tap()
      let allow = app.buttons["waiting-once"].firstMatch
      XCTAssertTrue(allow.waitForExistence(timeout: 5), "The list shows the approval's choices")
      XCTAssertTrue(
        app.staticTexts["Seeded work session"].exists, "Each item names its session")
      XCTAssertEqual(
        app.staticTexts["waiting-label"].firstMatch.label.lowercased(), "push",
        "An outward action is labeled by what it does")
      keepScreenshot("waiting-list")
      allow.tap()
    } else {
      XCTAssertTrue(row.waitForExistence(timeout: 5), "The sidebar lists the parked approval")
      XCTAssertTrue(
        row.label.lowercased().contains("push"), "An outward action is labeled by what it does")
      row.tap()
      let allow = app.buttons["parked-approval-once"].firstMatch
      XCTAssertTrue(allow.waitForExistence(timeout: 5), "The approval opens in place")
      keepScreenshot("waiting-card")
      allow.tap()
    }

    let undelivered = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "couldn't be delivered")
    ).firstMatch
    XCTAssertTrue(
      undelivered.waitForExistence(timeout: 5),
      "The answer goes through the conversation's own path, which names a session it cannot reach"
    )
    keepScreenshot("waiting-answered")
  }

  @MainActor
  private func keepScreenshot(_ name: String) {
    let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
