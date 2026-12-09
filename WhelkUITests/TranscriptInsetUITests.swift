import XCTest

final class TranscriptInsetUITests: XCTestCase {
  override func setUpWithError() throws { continueAfterFailure = false }

  @MainActor private func settle(_ s: TimeInterval) {
    let d = expectation(description: "settled")
    DispatchQueue.main.asyncAfter(deadline: .now() + s) { d.fulfill() }
    wait(for: [d], timeout: s + 5)
  }

  @MainActor private func openChat() throws -> (XCUIApplication, XCUIElement) {
    let app = try XCUIApplication.launchedWithMockServer()
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10), "Main UI should appear")
    newChat.tap()
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    return (app, composer)
  }

  @MainActor
  func testTheComposerBarSitsAboveTheHomeIndicatorRatherThanOnIt() throws {
    let (app, composer) = try openChat()
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)).tap()
    XCTAssertTrue(
      app.keyboards.firstMatch.waitForNonExistence(timeout: 5),
      "the keyboard must be away for this to measure the home indicator")
    settle(0.8)
    print("GEOMETRY composer=\(composer.frame) screen=\(app.frame)")
    try? XCUIScreen.main.screenshot().pngRepresentation.write(
      to: URL(fileURLWithPath: "/tmp/rd731-v2.png"))
    XCTAssertGreaterThanOrEqual(
      app.frame.maxY - composer.frame.maxY, 20,
      "the composer's controls sit in the home indicator region: composer.maxY="
        + "\(composer.frame.maxY) screen.maxY=\(app.frame.maxY)")
  }

  @MainActor
  func testTheSendControlStaysAboveTheKeyboard() throws {
    let (app, composer) = try openChat()
    composer.tap()
    let keyboard = app.keyboards.firstMatch
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "the keyboard should appear")
    settle(0.8)
    let send = app.buttons["Send"].firstMatch
    XCTAssertTrue(send.waitForExistence(timeout: 5), "the Send control should exist")
    print("GEOMETRY send=\(send.frame) keyboard=\(keyboard.frame)")
    try? XCUIScreen.main.screenshot().pngRepresentation.write(
      to: URL(fileURLWithPath: "/tmp/whk1808-composer-keyboard.png"))
    XCTAssertLessThanOrEqual(
      send.frame.maxY, keyboard.frame.minY + 1,
      "the Send control is drawn under the keyboard: send.maxY=\(send.frame.maxY) "
        + "keyboard.minY=\(keyboard.frame.minY)")
    XCTAssertTrue(send.isHittable, "the Send control is covered and cannot be tapped")
  }

  @MainActor
  func testTheWorkSessionSendControlStaysAboveTheKeyboard() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-agentServerURL", mockServerURL,
    ]
    app.launchAndSettle()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10), "Main UI should appear")
    newChat.tap()

    let chatOptions = app.buttons["Chat options"].firstMatch
    XCTAssertTrue(chatOptions.waitForExistence(timeout: 5), "Chat options should be present")
    chatOptions.tap()
    let armEntry = app.buttons["add-workspace-button"].firstMatch
    XCTAssertTrue(armEntry.waitForExistence(timeout: 5), "Chat options should offer arming")
    armEntry.tap()
    let armAndGo = app.buttons["arm-and-go-button"].firstMatch
    XCTAssertTrue(armAndGo.waitForExistence(timeout: 10), "The arm sheet should present")
    expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: armAndGo)
    waitForExpectations(timeout: 30)
    armAndGo.tap()
    XCTAssertTrue(armAndGo.waitForNonExistence(timeout: 60), "The conversation should arm")

    let armedHeader = app.descendants(matching: .any)["armed-header"].firstMatch
    XCTAssertTrue(armedHeader.waitForExistence(timeout: 15), "The armed header should appear")

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 10), "The Work composer should appear")
    composer.tap()
    let keyboard = app.keyboards.firstMatch
    XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "the keyboard should appear")
    settle(0.8)
    let send = app.buttons["Send"].firstMatch
    XCTAssertTrue(send.waitForExistence(timeout: 5), "the Send control should exist")
    print("GEOMETRY work send=\(send.frame) keyboard=\(keyboard.frame)")
    try? XCUIScreen.main.screenshot().pngRepresentation.write(
      to: URL(fileURLWithPath: "/tmp/whk1808-work-composer.png"))
    XCTAssertLessThanOrEqual(
      send.frame.maxY, keyboard.frame.minY + 1,
      "the Work Send control is drawn under the keyboard: send.maxY=\(send.frame.maxY) "
        + "keyboard.minY=\(keyboard.frame.minY)")
    XCTAssertTrue(send.isHittable, "the Work Send control is covered and cannot be tapped")
  }

  @MainActor
  func testAWaitingTurnIsNotDrawnUnderTheComposer() throws {
    let (app, composer) = try openChat()
    composer.tapAndType("ponder the tides !hang", in: app)
    app.buttons["Send"].firstMatch.tap()

    let pending = app.descendants(matching: .any)["pending-turn-indicator"].firstMatch
    XCTAssertTrue(pending.waitForExistence(timeout: 15), "Waiting row should appear")
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)).tap()
    _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)
    settle(1.0)

    XCTAssertLessThanOrEqual(
      pending.frame.maxY, composer.frame.minY,
      "the waiting row is drawn over the composer: pending.maxY=\(pending.frame.maxY) "
        + "composer.minY=\(composer.frame.minY)")
  }
}
