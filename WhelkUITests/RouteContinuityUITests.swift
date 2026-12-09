import XCTest

final class RouteContinuityUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testAFailedRouteContinuesOnTheNextRouteWithoutANewUserTurn() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-failed-route",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded failed route")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The seeded conversation is listed")
    seeded.tap()

    let next = app.buttons["turn-error-continue"].firstMatch
    XCTAssertTrue(next.waitForExistence(timeout: 10), "The failed turn offers the next route")
    XCTAssertTrue(next.label.contains("Mock"), "The offer names the route: \(next.label)")
    XCTAssertTrue(app.buttons["turn-error-retry"].firstMatch.exists, "Retry stays on offer")
    next.tap()

    XCTAssertTrue(
      app.descendants(matching: .any)["turn-error"].firstMatch.waitForNonExistence(timeout: 20),
      "The turn answered on the next route")
    let asked = app.staticTexts.matching(
      NSPredicate(format: "label == %@", "Plan a day in Porto."))
    XCTAssertEqual(asked.count, 1, "Continuing sent no second user turn")
  }
}
