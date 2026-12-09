import XCTest

final class SettingsStatesUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testPopulatedInferenceShowsTheSeededSourceAndAnAddAction() throws {
    let app = try XCUIApplication.launchedWithMockServer()
    XCTAssertTrue(
      app.openSettingsCategory("inference"),
      "Settings should open and the Inference category should be reachable")

    let inference = app.staticTexts["INFERENCE"].firstMatch
    XCTAssertTrue(
      inference.waitForExistence(timeout: 10),
      "Inference lists the sources answers are computed from")

    XCTAssertTrue(
      app.staticTexts["Mock"].firstMatch.waitForExistence(timeout: 10),
      "The seeded endpoint appears as a source in the Inference list")

    let addButton = app.buttons["add-inference-button"].firstMatch
    XCTAssertTrue(
      app.swipeUpUntilHittable(addButton, from: inference),
      "A person who owns the roster can add an inference source")
  }

  @MainActor
  func testRosterLockedShowsSharedSectionAndHidesAdd() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset", "-whelk-seed-shared-server"]
    app.launchAndSettle()
    XCTAssertTrue(
      app.openSettingsCategory("whelkServer"),
      "Settings should open and the Whelk Server category should be reachable")

    let header = app.staticTexts["WHELK SERVER"].firstMatch
    XCTAssertTrue(
      header.waitForExistence(timeout: 10), "The Whelk Server category should open")

    let shared = app.staticTexts["SHARED BY FIELD OPS"].firstMatch
    XCTAssertTrue(
      app.swipeUpUntilHittable(shared, from: header),
      "A shared roster lists its servers under a Shared by section")

    XCTAssertTrue(
      app.staticTexts["Shared Studio"].firstMatch.waitForExistence(timeout: 5),
      "The shared server appears in that section")

    XCTAssertFalse(
      app.buttons["add-server-button"].firstMatch.waitForExistence(timeout: 3),
      "A locked roster cannot be changed here, so no Add a server action shows")
  }
}
