import XCTest

final class RealServerE2ETests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testStreamsARealReplyOverTheNetwork() throws {
    let env = ProcessInfo.processInfo.environment
    guard let serverURL = env["WHELK_REAL_SERVER_URL"] else {
      throw XCTSkip("WHELK_REAL_SERVER_URL not set — real-server E2E is opt-in")
    }
    let chatModel = env["WHELK_REAL_SERVER_MODEL"]

    _ = chatModel

    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset"]
    app.launchAndSettle()

    XCTAssertTrue(app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10))
    app.buttons["Continue"].firstMatch.tap()

    let direct = app.buttons["setup-provider-direct-choice"].firstMatch
    XCTAssertTrue(direct.waitForExistence(timeout: 10))
    direct.tap()

    let urlField = app.descendants(matching: .any)["setup-address-field"].firstMatch
    XCTAssertTrue(urlField.waitForExistence(timeout: 5))
    urlField.typeExactlyOnOneLine(serverURL, in: app)

    app.buttons["setup-test-hub"].firstMatch.tap()
    let reached = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Reached")
    ).firstMatch
    XCTAssertTrue(reached.waitForExistence(timeout: 30), "Real server should answer /v1/models")

    app.buttons["Continue"].firstMatch.tap()
    app.buttons["Open Whelk"].firstMatch.tap()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10))
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5))
    composer.tapAndType("Reply with exactly one short sentence about the sea.", in: app)
    app.buttons["Send"].firstMatch.tap()

    let send = app.buttons["Send"].firstMatch
    XCTAssertTrue(
      send.waitForExistence(timeout: 240), "Turn should complete and the composer return to Send")

    if let chatModel {
      let footer = app.staticTexts.matching(
        NSPredicate(format: "label CONTAINS %@ AND NOT label BEGINSWITH %@", chatModel, "Waiting")
      ).firstMatch
      XCTAssertTrue(
        footer.waitForExistence(timeout: 10),
        "A completed turn should show the model-name footer"
      )
    }
  }
}
