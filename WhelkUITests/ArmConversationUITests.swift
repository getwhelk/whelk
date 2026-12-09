import XCTest

final class ArmConversationUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  private let armBudget: TimeInterval = 45

  @MainActor
  func testArmingAPlainChatMidConversationShowsHeaderAndDivider() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    XCTAssertTrue(
      app.openSettingsCategory("agents"),
      "Settings should open and the Agents category should be reachable")
    let addServer = app.buttons["add-agent-button"].firstMatch
    XCTAssertTrue(
      app.swipeUpUntilHittable(addServer, from: app.staticTexts["WHERE WORK RUNS"].firstMatch),
      "Agents should offer adding a Work backend")
    addServer.tap()
    let openCode = app.buttons["add-address-opencode"].firstMatch
    XCTAssertTrue(
      app.swipeUpUntilHittable(openCode, from: app.staticTexts["ON YOUR NETWORK"].firstMatch),
      "The flow should offer adding an agent backend by address")
    openCode.tap()
    let agentField = app.descendants(matching: .any)["server-url-field"].firstMatch
    XCTAssertTrue(
      agentField.waitForExistence(timeout: 5), "The agent form should expose a base URL field")
    agentField.typeExactlyOnOneLine(mockServerURL, in: app)
    app.buttons["Save"].firstMatch.tap()
    XCTAssertTrue(
      agentField.waitForNonExistence(timeout: 5),
      "Saving the agent server should dismiss the add sheet"
    )
    XCTAssertTrue(
      app.staticTexts["OpenCode"].waitForExistence(timeout: 5),
      "The saved agent server should appear in Settings as an agent backend"
    )
    let done = app.buttons["Done"].firstMatch
    if !done.exists {
      app.navigationBars.buttons.element(boundBy: 0).tap()
    }
    XCTAssertTrue(done.waitForExistence(timeout: 5), "Settings should offer Done")
    done.tap()
    XCTAssertTrue(done.waitForNonExistence(timeout: 5), "Done should dismiss Settings")

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    newChat.tap()
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()
    let reply = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).firstMatch
    XCTAssertTrue(
      reply.waitForExistence(timeout: 60), "The plain-chat reply should stream in before arming")

    let chatOptions = app.buttons["Chat options"].firstMatch
    XCTAssertTrue(
      chatOptions.waitForExistence(timeout: 5),
      "The chat options menu should be a visible toolbar control")
    chatOptions.tap()
    let armEntry = app.buttons["add-workspace-button"].firstMatch
    XCTAssertTrue(
      armEntry.waitForExistence(timeout: 5),
      "Chat options should offer mid-conversation arming as a visible item, not only a Send long-press"
    )
    armEntry.tap()

    let armAndGo = app.buttons["arm-and-go-button"].firstMatch
    XCTAssertTrue(
      armAndGo.waitForExistence(timeout: 10), "The arm sheet should present with an Arm button"
    )
    expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: armAndGo)
    waitForExpectations(timeout: 30)
    armAndGo.tap()

    let armError = app.descendants(matching: .any)["arm-error"].firstMatch
    XCTAssertTrue(
      armAndGo.waitForNonExistence(timeout: armBudget),
      "The arm sheet should dismiss once the conversation is armed. It is still "
        + "presented, so arm() did not return successfully. The sheet reads: "
        + (armError.exists ? armError.label : "(no error shown, so arm() is still in flight)")
    )

    let armedHeader = app.descendants(matching: .any)["armed-header"].firstMatch
    XCTAssertTrue(
      armedHeader.waitForExistence(timeout: 15),
      "The armed header should appear once the conversation is armed"
    )

    let divider = app.descendants(matching: .any)["boundary-divider"].firstMatch
    XCTAssertTrue(
      app.scrollUpUntilFound(divider, timeout: 15),
      "An arm boundary divider should render at its recorded log position"
    )
  }
}

extension XCUIApplication {
  func scrollUpUntilFound(_ element: XCUIElement, timeout: TimeInterval) -> Bool {
    if element.waitForExistence(timeout: 2) { return true }
    let deadline = Date().addingTimeInterval(timeout)
    let transcript = scrollViews.firstMatch
    guard transcript.exists else { return element.exists }
    while Date() < deadline {
      transcript.swipeDown()
      if element.exists { return true }
    }
    return element.exists
  }
}
