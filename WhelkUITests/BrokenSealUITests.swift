import XCTest

final class BrokenSealUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  private func launchedWithBrokenSeal() throws -> XCUIApplication {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-broken-seal",
    ]
    app.launchAndSettle()
    return app
  }

  @MainActor
  private func capture(_ app: XCUIApplication, _ name: String) {
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }

  @MainActor
  func testABrokenSealExplainsItselfAndRecoversIntoANewSealedConversation() throws {
    let app = try launchedWithBrokenSeal()

    let seeded = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Seeded broken seal")
    ).firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The seeded conversation is listed")
    seeded.tap()

    let banner = app.descendants(matching: .any)["broken-seal-banner"].firstMatch
    XCTAssertTrue(banner.waitForExistence(timeout: 10), "A broken seal shows its notice")
    XCTAssertTrue(
      app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "does not show"))
        .firstMatch.exists,
      "The notice says what the seal does not prove"
    )
    capture(app, "broken-seal-banner")

    let copy = app.buttons["broken-seal-copy"].firstMatch
    XCTAssertTrue(copy.waitForExistence(timeout: 5))
    copy.tap()

    XCTAssertTrue(
      app.staticTexts["Nothing, until now."].firstMatch.waitForExistence(timeout: 10),
      "The copy holds the finished messages"
    )
    XCTAssertFalse(
      app.descendants(matching: .any)["broken-seal-banner"].firstMatch.waitForExistence(
        timeout: 2),
      "The new conversation is sealed, so it shows no notice"
    )
  }
}
