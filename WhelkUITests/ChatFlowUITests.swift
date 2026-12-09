import XCTest

final class ChatFlowUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testTheReplyFooterHidesTokenDetailUntilExpanded() throws {
    let app = try XCUIApplication.launchedWithMockServer()
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 10), "Main UI should appear")
    newChat.tap()
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tapAndType("hello there", in: app)
    app.buttons["Send"].firstMatch.tap()

    let toggle = app.descendants(matching: .any)["footer-detail-toggle"].firstMatch
    XCTAssertTrue(
      toggle.waitForExistence(timeout: 30), "The reply footer shows a detail toggle")

    let tokenDetail = app.descendants(matching: .any).matching(
      NSPredicate(format: "label CONTAINS[c] %@", "tokens")
    ).firstMatch
    XCTAssertFalse(
      tokenDetail.exists, "The token detail is hidden in the collapsed footer, so the line fits")
    toggle.tap()
    XCTAssertTrue(
      tokenDetail.waitForExistence(timeout: 5),
      "Tapping the toggle reveals the model and token detail")
  }

  @MainActor
  private func launchOnboardAndStartChat() throws -> (app: XCUIApplication, composer: XCUIElement) {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset"]
    app.launchAndSettle()

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run should open on the one setup flow")
    app.buttons["Continue"].firstMatch.tap()

    let direct = app.buttons["setup-provider-direct-choice"].firstMatch
    XCTAssertTrue(
      direct.waitForExistence(timeout: 10),
      "The answer step offers the direct runtime option under the other ways to answer")
    direct.tap()

    let urlField = app.descendants(matching: .any)["setup-address-field"].firstMatch
    XCTAssertTrue(urlField.waitForExistence(timeout: 5), "The direct path needs its address field")
    urlField.typeExactlyOnOneLine(mockServerURL, in: app)

    app.buttons["setup-test-hub"].firstMatch.tap()
    let reached = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "Reached")
    ).firstMatch
    XCTAssertTrue(
      reached.waitForExistence(timeout: 10),
      "The connection test should reach the mock server")

    app.buttons["Continue"].firstMatch.tap()
    app.buttons["Open Whelk"].firstMatch.tap()

    let composer = app.chatComposer
    XCTAssertTrue(
      composer.waitForExistence(timeout: 10),
      "Finishing with a server lands in a ready conversation, so the composer is here")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)
    _ = composer.promptOnceEmptied(in: app)
    return (app, composer)
  }

  @MainActor
  func testTappingTheEmptyTranscriptDismissesTheKeyboard() throws {
    let app = try XCUIApplication.launchedWithMockServer()
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    newChat.tap()

    XCTAssertTrue(
      app.keyboards.firstMatch.waitForExistence(timeout: 5),
      "An empty conversation focuses the composer, which is what traps the keyboard")

    let notice = app.staticTexts.matching(identifier: "empty-transcript-notice").firstMatch
    XCTAssertTrue(notice.waitForExistence(timeout: 5), "An empty conversation shows its notice")
    notice.tap()

    XCTAssertTrue(
      app.keyboards.firstMatch.waitForNonExistence(timeout: 5),
      "Tapping the transcript should put the keyboard away")
  }

  @MainActor
  private func launchSeededAndStartChat() throws -> (
    app: XCUIApplication, composer: XCUIElement
  ) {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(
      newChat.waitForExistence(timeout: 5), "Main UI should appear once a server exists")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)
    return (app, composer)
  }

  @MainActor
  func testTheFirstAnswerFromYourOwnModelShowsTuckOnce() throws {
    let (app, composer) = try launchSeededAndStartChat()

    composer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()
    let mark = app.descendants(matching: .any).matching(identifier: "first-answer-mark")
    XCTAssertTrue(
      mark.firstMatch.waitForExistence(timeout: 60), "The first answer should carry Tuck")

    app.chatComposer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()
    let second = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).element(boundBy: 1)
    XCTAssertTrue(second.waitForExistence(timeout: 60), "The second answer should render")
    XCTAssertEqual(mark.count, 1, "Only the first answer carries Tuck")
  }

  @MainActor
  func testOnboardingAddServerThenChatStreamsCannedReply() throws {
    let (app, composer) = try launchOnboardAndStartChat()

    composer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()

    let streamed = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).firstMatch
    XCTAssertTrue(streamed.waitForExistence(timeout: 60), "Streamed reply should render")

    let copyButton = app.buttons.matching(
      NSPredicate(format: "label BEGINSWITH %@", "Copy")
    ).firstMatch
    XCTAssertTrue(copyButton.waitForExistence(timeout: 10), "Code block copy button should render")

    let composer2 = app.chatComposer
    composer2.tapAndType("stream then vanish !drop", in: app)
    app.buttons["Send"].firstMatch.tap()

    let partial = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).element(boundBy: 1)
    XCTAssertTrue(
      partial.waitForExistence(timeout: 60), "Partial reply should render before the drop")

    let errorText = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS[c] %@", "connection dropped")
    ).firstMatch
    XCTAssertTrue(
      errorText.waitForExistence(timeout: 15), "Drop should surface a human-readable error")

    XCTAssertTrue(
      app.buttons["Send"].firstMatch.waitForExistence(timeout: 10),
      "Send should return after the failed turn")
  }

  @MainActor
  func testAnAnswerCutMidReplyReconnectsAndKeepsTheWholeAnswer() throws {
    let (app, composer) = try launchSeededAndStartChat()

    composer.tapAndType("keep this answer !resume", in: app)
    app.buttons["Send"].firstMatch.tap()

    let reconnecting = app.descendants(matching: .any)["reconnecting-indicator"]
    XCTAssertTrue(
      reconnecting.waitForExistence(timeout: 30),
      "A dropped answer should show that it reconnects, not an error")

    let ending = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "The harness is the durable asset")
    ).firstMatch
    XCTAssertTrue(
      ending.waitForExistence(timeout: 30), "The rest of the answer should arrive after the drop")
    XCTAssertFalse(
      app.staticTexts.matching(NSPredicate(format: "label CONTAINS[c] %@", "connection dropped"))
        .firstMatch.exists,
      "A resumed answer shows no drop error")
  }

  @MainActor
  func testPendingIndicatorAndStopDuringSilentPromptProcessing() throws {
    let (app, composer) = try launchSeededAndStartChat()

    composer.tapAndType("ponder the tides !hang", in: app)
    app.buttons["Send"].firstMatch.tap()

    let pending = app.descendants(matching: .any)["pending-turn-indicator"].firstMatch
    XCTAssertTrue(
      pending.waitForExistence(timeout: 10),
      "Waiting indicator should appear before the first token")

    let stop = app.buttons["Stop generating"].firstMatch
    XCTAssertTrue(
      stop.waitForExistence(timeout: 5), "Stop should be available while the request is in flight")
    stop.tap()

    XCTAssertTrue(
      app.buttons["Send"].firstMatch.waitForExistence(timeout: 10),
      "Send should return after stopping")
    XCTAssertTrue(
      pending.waitForNonExistence(timeout: 5),
      "Waiting indicator should clear once the turn is stopped"
    )
  }

  @MainActor
  func testAnAutomaticSendIsRoutedByTheCoreAndAnswered() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-automaticRouting", "YES",
    ]
    app.launchAndSettle()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    newChat.tap()
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)

    composer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()

    let notice = app.staticTexts["Automatic · General → \(model)"].firstMatch
    XCTAssertTrue(
      notice.waitForExistence(timeout: 15),
      "The automatic route should name the task and the model the core chose")
    let streamed = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).firstMatch
    XCTAssertTrue(streamed.waitForExistence(timeout: 60), "The routed turn should stream a reply")
  }

  @MainActor
  func testTheFirstMessageSurvivesBeingSentInTheOnlyConversation() throws {
    let app = try XCUIApplication.launchedWithMockServer()
    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    newChat.tap()

    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)

    let sentence = "I am not sure why this happens"
    composer.tapAndType(sentence, in: app)
    app.buttons["Send"].firstMatch.tap()

    XCTAssertTrue(
      app.staticTexts[sentence].firstMatch.waitForExistence(timeout: 10),
      "The sent message must stay in the open transcript")
  }

  @MainActor
  func testTheFirstMessageSurvivesInASecondChat() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    newChat.tap()
    var composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)
    composer.tapAndType("the first conversation", in: app)
    app.buttons["Send"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["the first conversation"].firstMatch.waitForExistence(timeout: 10),
      "The first conversation should hold its own message")

    app.navigationBars.buttons.element(boundBy: 0).tap()
    let newChatAgain = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChatAgain.waitForExistence(timeout: 5), "Back at the list")
    newChatAgain.tap()

    composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear again")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)

    let sentence = "I am not sure why this happens"
    composer.tapAndType(sentence, in: app)
    XCTAssertEqual(
      composer.value as? String, sentence,
      "The composer should hold what was typed before Send is pressed")
    let send = app.buttons["Send"].firstMatch
    XCTAssertTrue(send.waitForExistence(timeout: 5), "Send should be offered for a non-empty draft")
    XCTAssertTrue(send.isEnabled, "Send should be enabled for a non-empty draft")
    send.tap()

    if !app.staticTexts[sentence].firstMatch.waitForExistence(timeout: 10) {
      let held = String(describing: composer.value)
      let title = app.navigationBars.firstMatch.identifier
      app.navigationBars.buttons.element(boundBy: 0).tap()
      let landed = app.staticTexts[sentence].firstMatch.waitForExistence(timeout: 5)
      let untitled = app.staticTexts.matching(identifier: "New Conversation").count
      XCTFail(
        """
        The sent message left the open transcript.
        Composer held: \(held)
        Navigation title: \(title)
        The message landed in a conversation: \(landed)
        Untitled rows: \(untitled)
        """)
    }
  }

}
