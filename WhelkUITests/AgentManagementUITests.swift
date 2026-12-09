import XCTest

final class AgentManagementUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testListDetailsMemoryAndHabitRunThroughTheServer() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-whelk-seed-server", mockServerURL, "-whelk-seed-model", "seed-model",
      "-whelk-seed-agents", "-whelk-agents-preview",
    ]
    app.launchAndSettle()

    let row = app.descendants(matching: .any)["agent-row-tuck"].firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 15), "The seeded agent is listed")
    row.tap()

    let seeded = app.staticTexts["Prefers rebase over merge."].firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The seeded memory shows in the details")

    let newMemory = app.descendants(matching: .any)["agent-memory-new"].firstMatch
    XCTAssertTrue(newMemory.waitForExistence(timeout: 5))
    newMemory.tapAndType("Remember the tide", in: app)
    app.descendants(matching: .any)["agent-memory-add"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Remember the tide"].firstMatch.waitForExistence(timeout: 10),
      "The added memory shows")

    app.descendants(matching: .any)["agent-memory-forget-1"].firstMatch.tap()
    let gone = NSPredicate(format: "exists == false")
    expectation(for: gone, evaluatedWith: app.staticTexts["Prefers rebase over merge."].firstMatch)
    waitForExpectations(timeout: 10)

    let pause = app.descendants(matching: .any)["agent-habit-pause-morning"].firstMatch
    XCTAssertTrue(pause.waitForExistence(timeout: 10), "The habit offers a pause control")
    XCTAssertTrue(app.buttons["Pause"].firstMatch.exists, "The habit starts running")
    pause.tap()
    XCTAssertTrue(
      app.buttons["Resume"].firstMatch.waitForExistence(timeout: 10),
      "The paused habit offers to resume")
    app.descendants(matching: .any)["agent-habit-pause-morning"].firstMatch.tap()
    XCTAssertTrue(
      app.buttons["Pause"].firstMatch.waitForExistence(timeout: 10),
      "The resumed habit offers to pause again")
  }

  @MainActor
  func testEmptyStateWithNoServer() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset", "-whelk-agents-preview"]
    app.launchAndSettle()

    XCTAssertTrue(
      app.descendants(matching: .any)["agents-empty"].firstMatch.waitForExistence(timeout: 15),
      "The empty state shows when no Whelk Server is set")
  }

  @MainActor
  func testErrorStateWhenTheServerIsUnreachable() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-whelk-seed-server", mockServerURL, "-whelk-seed-model", "seed-model",
      "-whelk-seed-agents-unreachable", "-whelk-agents-preview",
    ]
    app.launchAndSettle()

    XCTAssertTrue(
      app.descendants(matching: .any)["agents-error"].firstMatch.waitForExistence(timeout: 20),
      "The error state shows when the server cannot be reached")
  }
}
