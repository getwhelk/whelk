import XCTest

final class FollowUpUITests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testAMessageSentDuringAReplyIsQueuedThenDeliveredInOrder() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-whelk-seed-server", mockServerURL, "-whelk-seed-model",
      "whelk/mock-slow-70b",
    ]
    app.launchAndSettle()
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10))
    newChat.tap()
    app.chatComposer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()
    XCTAssertTrue(app.buttons["Stop generating"].waitForExistence(timeout: 30))

    app.chatComposer.tapAndType("And then the server", in: app)
    app.buttons["Send"].firstMatch.tap()
    let queued = app.descendants(matching: .any).matching(identifier: "follow-up-queued")
      .firstMatch
    XCTAssertTrue(queued.waitForExistence(timeout: 5), "the follow-up shows at once")

    XCTAssertTrue(
      queued.waitForNonExistence(timeout: 180), "the follow-up goes when the reply ends")
    let delivered = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "And then the server")
    ).firstMatch
    XCTAssertTrue(delivered.waitForExistence(timeout: 10), "it lands as the next user turn")
  }
}
