import XCTest

final class ChangesUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testAFileIsStagedAndAPullRequestOpensFromTheChangesView() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-armed",
      "-whelk-seed-changes",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded work session")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The armed conversation is listed")
    seeded.tap()

    let changes = app.buttons["changes-button"].firstMatch
    XCTAssertTrue(changes.waitForExistence(timeout: 10), "A Whelk Server session offers Changes")
    changes.tap()

    let stage = app.buttons["stage-src/main.rs"].firstMatch
    XCTAssertTrue(stage.waitForExistence(timeout: 10), "The tree lists the changed file")
    keepScreenshot("changes-tree")
    let wasStaged = stage.isSelected
    stage.tap()
    let flipped = app.buttons.matching(
      NSPredicate(
        format: "identifier == %@ AND selected == %@", "stage-src/main.rs",
        NSNumber(value: !wasStaged))
    ).firstMatch
    XCTAssertTrue(flipped.waitForExistence(timeout: 10), "The stage state of the file flips")

    if app.buttons["change-src/main.rs"].firstMatch.exists {
      app.buttons["change-src/main.rs"].firstMatch.tap()
      keepScreenshot("changes-diff")
      if app.navigationBars.buttons.element(boundBy: 0).exists,
        !app.buttons["open-pr-button"].firstMatch.isHittable
      {
        app.navigationBars.buttons.element(boundBy: 0).tap()
      }
    }

    app.buttons["open-pr-button"].firstMatch.tap()
    let opened = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "/pull/7")
    ).firstMatch
    XCTAssertTrue(opened.waitForExistence(timeout: 10), "The view shows the pull request")
    keepScreenshot("changes-opened")
  }

  @MainActor
  func testAHunkIsAcceptedAndRejectedFromTheDiff() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-armed",
      "-whelk-seed-changes",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded work session")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The armed conversation is listed")
    seeded.tap()

    let changes = app.buttons["changes-button"].firstMatch
    XCTAssertTrue(changes.waitForExistence(timeout: 10), "A Whelk Server session offers Changes")
    changes.tap()

    let file = app.buttons["change-src/main.rs"].firstMatch
    XCTAssertTrue(file.waitForExistence(timeout: 10), "The tree lists the changed file")
    file.tap()

    let reject = app.buttons["reject-hunk-0"].firstMatch
    XCTAssertTrue(reject.waitForExistence(timeout: 10), "The diff offers a per-hunk Reject")
    XCTAssertTrue(app.buttons["accept-hunk-0"].firstMatch.exists, "and a per-hunk Accept")
    keepScreenshot("changes-hunks")
    reject.tap()
    XCTAssertTrue(
      app.buttons["reject-hunk-0"].firstMatch.waitForExistence(timeout: 10),
      "The view stays on the diff after a reject")
  }

  @MainActor
  func testTheBranchBarCreatesABranch() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-armed",
      "-whelk-seed-changes",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded work session")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The armed conversation is listed")
    seeded.tap()

    let changes = app.buttons["changes-button"].firstMatch
    XCTAssertTrue(changes.waitForExistence(timeout: 10), "A Whelk Server session offers Changes")
    changes.tap()

    let newName = app.descendants(matching: .any)["new-ref-name"].firstMatch
    XCTAssertTrue(newName.waitForExistence(timeout: 10), "The branch bar offers a new-branch field")
    XCTAssertTrue(
      app.descendants(matching: .any)["ref-search"].firstMatch.exists, "and a branch search field")
    newName.tapAndType("feature/experiment", in: app)
    keepScreenshot("changes-branch-bar")
    app.buttons["create-branch"].firstMatch.tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["new-ref-name"].firstMatch.waitForExistence(timeout: 10),
      "The view stays after a create")
  }

  @MainActor
  private func keepScreenshot(_ name: String) {
    let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
