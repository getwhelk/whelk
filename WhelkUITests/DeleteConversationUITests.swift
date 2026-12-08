import XCTest

final class DeleteConversationUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  private static let prompt = "!artifact"

  @MainActor
  private func launchWithOneConversation() throws -> XCUIApplication {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(
      newChat.waitForExistence(timeout: 5), "Main UI should appear once a server exists")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tapAndType(Self.prompt, in: app)
    app.buttons["Send"].firstMatch.tap()

    let replyTail = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Open it to see it rendered")
    ).firstMatch
    XCTAssertTrue(replyTail.waitForExistence(timeout: 25), "The reply should stream to completion")

    let back = app.navigationBars.buttons["Whelk"].firstMatch
    if back.exists { back.tap() }
    return app
  }

  @MainActor
  private func row(in app: XCUIApplication) -> XCUIElement {
    app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", Self.prompt)
    ).firstMatch
  }

  @MainActor
  func testDeletingAsksBeforeItDeletes() throws {
    let app = try launchWithOneConversation()

    let target = row(in: app)
    XCTAssertTrue(target.waitForExistence(timeout: 10), "The conversation should be listed")
    target.swipeLeft()

    let deleteAction = app.buttons["Delete"].firstMatch
    XCTAssertTrue(deleteAction.waitForExistence(timeout: 5), "A trailing swipe should offer Delete")
    deleteAction.tap()

    let confirm = app.buttons["Delete the chat"].firstMatch
    XCTAssertTrue(
      confirm.waitForExistence(timeout: 5),
      "Deleting must ask first: there is no undo on this device"
    )
    XCTAssertTrue(
      app.staticTexts.matching(
        NSPredicate(format: "label CONTAINS %@", "there is no undo here")
      ).firstMatch.exists,
      "The question should state the consequence, not only ask"
    )

    app.buttons["Keep it"].firstMatch.tap()
    XCTAssertTrue(
      row(in: app).waitForExistence(timeout: 5),
      "Canceling must keep the conversation"
    )

    row(in: app).swipeLeft()
    app.buttons["Delete"].firstMatch.tap()
    let confirmAgain = app.buttons["Delete the chat"].firstMatch
    XCTAssertTrue(confirmAgain.waitForExistence(timeout: 5))
    confirmAgain.tap()

    XCTAssertTrue(
      row(in: app).waitForNonExistence(timeout: 5),
      "Confirming should delete the conversation"
    )
  }
}
