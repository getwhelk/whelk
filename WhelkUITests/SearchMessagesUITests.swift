import XCTest

final class SearchMessagesUITests: XCTestCase {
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
  func testAWordOnlyInAMessageIsFound() throws {
    let app = try launchWithOneConversation()

    let field = app.searchFields.firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 5), "The list should offer a search field")
    field.tap()
    field.typeText("rendered")

    let header = app.staticTexts["MESSAGES"].firstMatch
    XCTAssertTrue(
      header.waitForExistence(timeout: 10),
      "The Messages section should appear for a word that is only in a message")

    XCTAssertFalse(
      app.otherElements["search-no-results"].exists,
      "The empty state must not cover a search that found messages")
  }

  @MainActor
  func testAWordInNothingStillSaysNoResults() throws {
    let app = try launchWithOneConversation()

    let field = app.searchFields.firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 5), "The list should offer a search field")
    field.tap()
    field.typeText("zzzquux")

    XCTAssertTrue(
      app.descendants(matching: .any)["search-no-results"].firstMatch
        .waitForExistence(timeout: 10),
      "A query matching no title and no message should still say so")
  }
}
