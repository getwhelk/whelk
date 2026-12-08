import XCTest

final class OpensAtLastMessageUITests: XCTestCase {
  override func setUpWithError() throws { continueAfterFailure = false }

  @MainActor private func settle(_ s: TimeInterval) {
    let d = expectation(description: "settled")
    DispatchQueue.main.asyncAfter(deadline: .now() + s) { d.fulfill() }
    wait(for: [d], timeout: s + 5)
  }

  @MainActor
  func testAConversationOpensAtItsLastMessage() throws {
    let app = try XCUIApplication.launchedWithMockServer()
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10), "Main UI should appear")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    for i in 1...6 {
      composer.tapAndType("turn \(i) reply at length so the log runs past one screen", in: app)
      app.buttons["Send"].firstMatch.tap()
      XCTAssertTrue(app.buttons["Send"].firstMatch.waitForExistence(timeout: 25), "turn \(i)")
      settle(0.3)
    }
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)).tap()
    _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)

    for _ in 0..<4 {
      app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        .press(
          forDuration: 0.05,
          thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9)))
    }
    settle(1.0)
    app.navigationBars.buttons.firstMatch.tap()
    settle(1.0)
    let row = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "turn 1 reply at length")
    ).firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 5), "the conversation should be in the list")
    row.tap()
    XCTAssertTrue(
      app.chatComposer.waitForExistence(timeout: 5), "tapping the row should open the conversation")
    settle(1.5)

    let last = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "turn 6")
    ).firstMatch
    XCTAssertTrue(
      last.exists && last.frame.maxY <= app.frame.maxY,
      "reopening did not land on the last message")
    XCTAssertGreaterThan(
      last.frame.minY, 0, "the last message is above the top of the screen, so it is not in view")
  }
}
