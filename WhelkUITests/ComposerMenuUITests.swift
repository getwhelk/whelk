import XCTest

final class ComposerMenuUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testTheDoorsSurviveATurnInFlight() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(
      newChat.waitForExistence(timeout: 5), "Main UI should appear once a server exists")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tapAndType("ponder the tides !hang", in: app)
    app.buttons["Send"].firstMatch.tap()

    let stop = app.buttons["Stop generating"].firstMatch
    XCTAssertTrue(
      stop.waitForExistence(timeout: 15),
      "A turn in flight should replace Send with Stop"
    )

    XCTAssertTrue(
      app.buttons["model-effort-pill"].firstMatch.waitForExistence(timeout: 5),
      "The model and effort pill should still be reachable while a turn runs"
    )

    stop.tap()

    XCTAssertTrue(
      app.buttons["add-to-session-button"].firstMatch.waitForExistence(timeout: 5),
      "The add-to-session door is reachable once the turn stops"
    )
  }

  @MainActor
  func testTheComposerKeyboardHasNoDoneButton() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(
      newChat.waitForExistence(timeout: 20), "Main UI should appear once a server exists")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 20), "Composer should appear")

    composer.focusForTyping(in: app)
    XCTAssertTrue(
      composer.hasKeyboardFocus, "Tapping the composer raises the keyboard")

    // The Done accessory is gone. The transcript still dismisses the keyboard
    // with a downward drag through the system scrollDismissesKeyboard modifier,
    // which a UI test cannot drive, so this test holds the removal and that the
    // keyboard still opens on a tap.
    XCTAssertFalse(
      app.buttons["composer-keyboard-done"].exists,
      "The keyboard Done accessory is gone")
  }

  @MainActor
  func testTheToolsSitInAToolbarBelowTheMessageField() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(
      newChat.waitForExistence(timeout: 5), "Main UI should appear once a server exists")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")

    let toolbar = app.descendants(matching: .any)["composer-toolbar"].firstMatch
    XCTAssertTrue(
      toolbar.waitForExistence(timeout: 5),
      "The composer tools sit in a toolbar below the message field")
    XCTAssertTrue(
      composer.frame.maxY <= toolbar.frame.minY + 1,
      "The message field sits above the toolbar, so the input has the full width")
    XCTAssertTrue(
      app.buttons["Send"].firstMatch.exists, "The send control is in the toolbar")
    XCTAssertTrue(
      app.descendants(matching: .any)["add-to-session-button"].firstMatch.exists,
      "The add-to-session control is in the toolbar")
  }
}
