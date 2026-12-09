import XCTest

final class CompactHeaderUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testTheHeaderHidesTheServerAddressUntilTheUserTaps() throws {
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

    let header = app.descendants(matching: .any)["armed-header"].firstMatch
    XCTAssertTrue(header.waitForExistence(timeout: 10), "The armed header appears")

    XCTAssertTrue(
      header.label.contains("Whelk Server"),
      "The header shows a compact product label by default")
    XCTAssertFalse(
      header.label.contains("127.0.0.1"),
      "The header hides the server address by default, so a screenshot does not leak it")
    XCTAssertTrue(
      header.isEnabled,
      "The header offers a reveal, so it is an enabled control")

    header.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()

    let revealed = app.descendants(matching: .any)["armed-header"].firstMatch
    let showsAddress = expectation(
      for: NSPredicate(format: "label CONTAINS %@", "127.0.0.1"),
      evaluatedWith: revealed)
    wait(for: [showsAddress], timeout: 5)
  }
}
