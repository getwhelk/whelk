import XCTest

final class RenameConversationUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  private static let prompt = "!artifact"
  private static let renamed = "Tide research, rewritten"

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
    XCTAssertTrue(replyTail.waitForExistence(timeout: 60), "The reply should stream to completion")

    let back = app.navigationBars.buttons["Whelk"].firstMatch
    if back.waitForExistence(timeout: 5) { back.tap() }
    return app
  }

  @MainActor
  private func row(in app: XCUIApplication, titled title: String) -> XCUIElement {
    app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", title)
    ).firstMatch
  }

  @MainActor
  func testRenamingFromTheListChangesTheTitle() throws {
    let app = try launchWithOneConversation()

    let generated = row(in: app, titled: Self.prompt)
    XCTAssertTrue(generated.waitForExistence(timeout: 10), "The conversation should be listed")

    generated.press(forDuration: 1.0)

    let renameAction = app.buttons["Rename"].firstMatch
    XCTAssertTrue(
      renameAction.waitForExistence(timeout: 5),
      "The context menu should offer Rename, beside Pin and Delete"
    )
    renameAction.tap()

    let field = app.textFields.firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 5), "Renaming should offer a text field")
    field.typeExactlyOnOneLine(Self.renamed, in: app)

    // A SwiftUI .alert with a focused TextField can drop the first tap on a
    // non-cancel button: the field resigns first responder on the same event
    // and the button's action never runs, leaving the alert open. Tap until it
    // actually dismisses.
    let renameIt = app.buttons["Rename it"].firstMatch
    for _ in 1...5 {
      renameIt.tap()
      if !renameIt.waitForExistence(timeout: 2) { break }
    }

    XCTAssertTrue(
      row(in: app, titled: Self.renamed).waitForExistence(timeout: 5),
      "The list should show the new title"
    )
    XCTAssertTrue(
      row(in: app, titled: Self.prompt).waitForNonExistence(timeout: 5),
      "The generated title should be gone, not shown beside the new one"
    )
  }
}
