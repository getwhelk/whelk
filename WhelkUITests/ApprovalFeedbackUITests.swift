import XCTest

final class ApprovalFeedbackUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testTheApprovalCardIsInlineWithItsToolCallAndReadsWaiting() throws {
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

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded work session")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The armed conversation is listed")
    seeded.tap()

    let banner = app.descendants(matching: .any)["permission-banner"].firstMatch
    XCTAssertTrue(banner.waitForExistence(timeout: 10), "The approval card shows")

    let waiting = app.descendants(matching: .any).matching(
      NSPredicate(format: "label CONTAINS %@", "waiting on permission")
    ).firstMatch
    XCTAssertTrue(
      waiting.waitForExistence(timeout: 5),
      "The pending tool call reads 'waiting on permission', not 'not executed'")

    XCTAssertGreaterThan(
      banner.frame.minY, waiting.frame.minY,
      "The approval card is inline below its tool call, not in a header above the reply: "
        + "banner.minY=\(banner.frame.minY) toolCall.minY=\(waiting.frame.minY)")
  }

  @MainActor
  func testTappingAnApprovalCommitsTheChoiceBeforeTheServerAnswers() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    // -whelk-slow-answer delays the server answer, so the committed state the
    // tap shows is observable. The point of the test is that the client
    // acknowledges the tap at once, without waiting on that answer.
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-armed",
      "-whelk-seed-parked",
      "-whelk-slow-answer",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded work session")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The armed conversation is listed")
    seeded.tap()

    let banner = app.descendants(matching: .any)["permission-banner"].firstMatch
    XCTAssertTrue(banner.waitForExistence(timeout: 10), "The pending permission shows its card")

    let allow = app.buttons["Allow once"].firstMatch
    XCTAssertTrue(allow.waitForExistence(timeout: 5), "The card offers the approve option")
    allow.tap()

    // The answer is still in flight, so the only thing that can replace the
    // approve button this quickly is the client committing the tap on its own.
    XCTAssertTrue(
      allow.waitForNonExistence(timeout: 1.5),
      "The approve button is replaced by the committed state at once, before the server answers"
    )
    XCTAssertTrue(
      banner.exists,
      "The card stays and shows the committed choice, so the tap is never in doubt"
    )
  }
}
