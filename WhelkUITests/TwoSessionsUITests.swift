import XCTest

final class TwoSessionsUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  private static let first = "pane alpha"
  private static let second = "pane bravo"

  @MainActor
  private func hideKeyboard(in app: XCUIApplication) {
    #if os(iOS)
      let hide = app.keyboards.buttons["Hide keyboard"].firstMatch
      if hide.exists, hide.isHittable { hide.tap() }
    #endif
  }

  @MainActor
  private var isPhone: Bool {
    #if os(iOS)
      UIDevice.current.userInterfaceIdiom == .phone
    #else
      false
    #endif
  }

  @MainActor
  private func showMenu(on target: XCUIElement) {
    #if os(macOS)
      target.rightClick()
    #else
      target.press(forDuration: 1.2)
    #endif
  }

  @MainActor
  private func startChat(_ prompt: String, in app: XCUIApplication) {
    hideKeyboard(in: app)
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10), "The list should offer a new chat")
    let reply = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).firstMatch
    newChat.tap()
    XCTAssertTrue(reply.waitForNonExistence(timeout: 10), "A new chat should open empty")
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "The composer should appear")
    composer.tapAndType(prompt, in: app)
    app.buttons["Send"].firstMatch.tap()
    XCTAssertTrue(reply.waitForExistence(timeout: 25), "The reply should stream")
    XCTAssertTrue(
      app.buttons["Stop generating"].waitForNonExistence(timeout: 120),
      "The reply should finish before the next step")
    hideKeyboard(in: app)
  }

  @MainActor
  private func row(_ title: String, in app: XCUIApplication) -> XCUIElement {
    #if os(macOS)
      let list = app.outlines.firstMatch
    #else
      let list = app.collectionViews.firstMatch
    #endif
    return list.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", title)
    ).firstMatch
  }

  @MainActor
  private func composers(in app: XCUIApplication) -> [XCUIElement] {
    app.descendants(matching: .any).matching(identifier: "chat-composer")
      .allElementsBoundByIndex
      .sorted { $0.frame.minX < $1.frame.minX }
  }

  @MainActor
  private func openBeside(_ title: String, in app: XCUIApplication) {
    let target = row(title, in: app)
    XCTAssertTrue(target.waitForExistence(timeout: 10), "\(title) should be listed")
    showMenu(on: target)
    let action = app.descendants(matching: .any)["open-beside"].firstMatch
    XCTAssertTrue(action.waitForExistence(timeout: 5), "A wide screen should offer Open Beside")
    action.tap()
  }

  @MainActor
  func testTwoSessionsSideBySide() throws {
    let app = try XCUIApplication.launchedWithMockServer()
    guard !isPhone else {
      try assertThePhoneKeepsOneSession(app)
      return
    }
    #if os(iOS)
      XCUIDevice.shared.orientation = .landscapeLeft
    #endif

    startChat(Self.first, in: app)
    startChat(Self.second, in: app)
    openBeside(Self.first, in: app)

    let divider = app.descendants(matching: .any)["pane-divider"].firstMatch
    XCTAssertTrue(divider.waitForExistence(timeout: 5), "Two sessions should show a divider")
    XCTAssertEqual(composers(in: app).count, 2, "Each pane should have its own composer")
    XCTAssertTrue(app.buttons["pane-close-primary"].exists)
    XCTAssertTrue(app.buttons["pane-close-beside"].exists)

    let filled = app.buttons.matching(identifier: "arrow.up.square.fill")
    XCTAssertEqual(filled.count, 1, "One screen fills one send button")
    composers(in: app)[1].tap()
    let besideFilled = NSPredicate { _, _ in
      filled.count == 1 && filled.firstMatch.frame.minX > divider.frame.maxX
    }
    expectation(for: besideFilled, evaluatedWith: nil)
    waitForExpectations(timeout: 5)
    hideKeyboard(in: app)

    let before = divider.value as? String
    let grip = divider.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    grip.press(forDuration: 0.3, thenDragTo: grip.withOffset(CGVector(dx: -160, dy: 0)))
    XCTAssertNotEqual(divider.value as? String, before, "A drag should resize the two panes")

    let message = app.buttons["You said: \(Self.second)"].firstMatch
    XCTAssertTrue(message.waitForExistence(timeout: 5), "The primary pane shows its message")
    XCTAssertLessThan(message.frame.midX, divider.frame.midX)
    let besideComposer = composers(in: app)[1]
    message.press(
      forDuration: 1.5, thenDragTo: besideComposer, withVelocity: .slow,
      thenHoldForDuration: 1)
    let dropped = NSPredicate(format: "value CONTAINS %@", Self.second)
    expectation(for: dropped, evaluatedWith: besideComposer)
    waitForExpectations(timeout: 10)
    XCTAssertEqual(
      app.staticTexts.matching(NSPredicate(format: "label == %@", Self.second))
        .allElementsBoundByIndex.filter { $0.frame.minX > divider.frame.maxX }.count,
      0,
      "A drop fills the composer and never sends"
    )

    app.buttons["pane-close-beside"].tap()
    XCTAssertTrue(divider.waitForNonExistence(timeout: 5), "Closing a pane leaves one session")
    XCTAssertEqual(composers(in: app).count, 1)
    XCTAssertTrue(app.staticTexts[Self.second].exists, "The primary session stays open")

    openBeside(Self.first, in: app)
    XCTAssertTrue(divider.waitForExistence(timeout: 5))
    app.buttons["pane-close-primary"].tap()
    XCTAssertTrue(divider.waitForNonExistence(timeout: 5))
    XCTAssertTrue(
      app.staticTexts[Self.first].waitForExistence(timeout: 5),
      "Closing the first pane moves the second session into its place"
    )
  }

  @MainActor
  private func assertThePhoneKeepsOneSession(_ app: XCUIApplication) throws {
    startChat(Self.first, in: app)
    app.returnToConversationList()
    let target = row(Self.first, in: app)
    XCTAssertTrue(target.waitForExistence(timeout: 10))
    showMenu(on: target)
    XCTAssertTrue(app.buttons["Rename"].firstMatch.waitForExistence(timeout: 5))
    XCTAssertFalse(
      app.buttons["open-beside"].exists, "The phone keeps one session at a time")
  }
}
