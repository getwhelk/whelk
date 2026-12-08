import XCTest

final class ArtifactGalleryUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testAnHTMLReplyAppearsInTheGalleryAndPreviews() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    newChat.tap()
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tapAndType("!artifact", in: app)
    app.buttons["Send"].firstMatch.tap()

    let tail = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Open it to see it rendered")
    ).firstMatch
    XCTAssertTrue(tail.waitForExistence(timeout: 60), "The reply should stream to completion")

    let back = app.navigationBars.buttons["Whelk"].firstMatch
    if back.waitForExistence(timeout: 5) { back.tap() }
    let artifacts = app.buttons["artifacts-button"].firstMatch
    XCTAssertTrue(
      artifacts.waitForExistence(timeout: 5), "The main UI should offer the artifact gallery")
    artifacts.tap()

    let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Tide Table"))
      .firstMatch
    XCTAssertTrue(
      row.waitForExistence(timeout: 10),
      "The gallery should list the artifact from the reply, titled from its document"
    )
    row.tap()

    let isolationNotice = app.staticTexts["This preview cannot reach the network."].firstMatch
    XCTAssertTrue(
      isolationNotice.waitForExistence(timeout: 10),
      "Opening an artifact should present the isolated preview, with its isolation stated"
    )
  }
}
