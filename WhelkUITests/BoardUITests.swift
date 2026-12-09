import XCTest

final class BoardUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testAPersonTicksAnItemOnTheProjectBoard() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-whelk-seed-server", mockServerURL, "-whelk-seed-model", "seed-model",
      "-whelk-seed-board",
    ]
    app.launchAndSettle()

    let projects = app.buttons["Projects"].firstMatch
    XCTAssertTrue(projects.waitForExistence(timeout: 10), "The projects button shows")
    projects.tap()
    let project = app.staticTexts["Seeded project"].firstMatch
    XCTAssertTrue(project.waitForExistence(timeout: 10), "The seeded project is listed")
    project.tap()
    let board = app.descendants(matching: .any)["project-board-link"].firstMatch
    XCTAssertTrue(board.waitForExistence(timeout: 10), "The project offers its board")
    board.tap()

    XCTAssertTrue(
      app.descendants(matching: .any)["board-card"].firstMatch.waitForExistence(timeout: 10),
      "The pinned cards show")
    XCTAssertTrue(app.staticTexts["On track"].firstMatch.exists, "The status card shows its state")
    let item = app.buttons["board-item-0"].firstMatch
    XCTAssertTrue(item.waitForExistence(timeout: 5))
    XCTAssertFalse(item.isSelected, "The item starts open")
    item.tap()
    let ticked = NSPredicate(format: "isSelected == true")
    expectation(for: ticked, evaluatedWith: app.buttons["board-item-0"].firstMatch)
    waitForExpectations(timeout: 5)
  }
}
