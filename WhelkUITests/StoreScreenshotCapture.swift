import XCTest

final class StoreScreenshotCapture: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
    try XCTSkipUnless(
      ProcessInfo.processInfo.environment["WHELK_CAPTURE"] == "1",
      "Store capture runs only when asked for. Run scripts/capture-store-screenshots.sh.")
  }

  private var pairURL: String {
    get throws {
      try XCTUnwrap(
        ProcessInfo.processInfo.environment["WHELK_CAPTURE_PAIR_URL"],
        "Set WHELK_CAPTURE_PAIR_URL to a whelk://pair link for the mock Whelk Server. "
          + "scripts/capture-store-screenshots.sh makes one.")
    }
  }

  private let chatModel = "qwen3-30b-a3b"

  @MainActor
  func testCaptureStory() throws {
    _ = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-whelk-seed-server", mockServerURL, "-whelk-seed-model", chatModel,
    ]
    app.launchAndSettle()
    if !app.buttons["New chat"].firstMatch.waitForExistence(timeout: 20) {
      app.terminate()
      app.launchAndSettle()
    }
    brought(app)

    openNewChat(app)
    send(app, "What does Whelk keep on my device?")
    XCTAssertTrue(
      showsText("durable asset", in: app, timeout: 90),
      "The mock's canned reply should finish streaming. Is the mock server on 41234?")
    leaveConversation(app)

    seedConversations(app)

    pair(app, with: try pairURL)

    armOpenConversation(app)
    approveTestRun(app)
    delegateAudits(app)

    leaveConversation(app)
    XCTAssertTrue(
      showsText("release note", in: app, timeout: 15),
      "A seeded conversation should be listed before the list shot")
    pause()
    capture("06-list", in: app)

    syncAcrossDevices(app)
  }

  @MainActor
  private func seedConversations(_ app: XCUIApplication) {
    for prompt in [
      "Draft the release note for the archive export.",
      "Summarize the tide table for Saturday.",
      "Plan a week of dinners from what is in the pantry.",
    ] {
      openNewChat(app)
      send(app, prompt)
      XCTAssertTrue(
        showsText("durable asset", in: app, timeout: 90),
        "Each seeded conversation should finish its reply before the next one opens")
      leaveConversation(app)
    }
  }

  @MainActor
  private func armOpenConversation(_ app: XCUIApplication) {
    reopenConversation(app, containing: "keep on my device")
    pause(1.5)
    capture("05-chat", in: app)
    let options = app.buttons["Chat options"].firstMatch
    XCTAssertTrue(options.waitForExistence(timeout: 15), "A conversation should offer its options")
    let armEntry = app.buttons["Add a workspace…"].firstMatch
    for _ in 0..<3 where !armEntry.exists {
      options.tap()
      _ = armEntry.waitForExistence(timeout: 3)
    }
    XCTAssertTrue(armEntry.waitForExistence(timeout: 10), "The options should offer Arm with agent")
    armEntry.tap()
    let arm = app.buttons["arm-and-go-button"].firstMatch
    XCTAssertTrue(arm.waitForExistence(timeout: 10), "The arm sheet should open")
    let task = app.textViews["arm-seed-field"].firstMatch
    XCTAssertTrue(
      task.waitForExistence(timeout: 30), "The arm sheet should offer the agent's task")
    replaceText(in: task, with: "Run the tests for the record before I ship.", app: app)
    #if os(iOS)
      app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        .press(
          forDuration: 0.05,
          thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.85)))
      _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)
    #endif
    XCTAssertTrue(arm.waitForExistence(timeout: 10), "The arm sheet should keep its Arm button")
    expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: arm)
    waitForExpectations(timeout: 30)
    pause(1.5)
    capture("01-arm", in: app)
    arm.tap()
    XCTAssertTrue(
      arm.waitForNonExistence(timeout: 45), "The arm sheet should close once the conversation arms")
    pause()
  }

  @MainActor
  private func approveTestRun(_ app: XCUIApplication) {
    let allow = app.buttons["Allow once"].firstMatch
    XCTAssertTrue(allow.waitForExistence(timeout: 30), "The test run should ask for approval")
    dismissKeyboard(app)
    pause(1.5)
    capture("02-approval", in: app)
    allow.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    let output = app.descendants(matching: .any).matching(
      NSPredicate(format: "label CONTAINS[c] %@", "opens_what_it_sealed")
    ).firstMatch
    XCTAssertTrue(
      output.waitForExistence(timeout: 30), "The test output should stream while the command runs")
    pause(1.5)
    capture("03-command-output", in: app)
    XCTAssertTrue(
      showsText("All 214 tests pass", in: app, timeout: 60),
      "The run should finish before the next turn")
  }

  @MainActor
  private func delegateAudits(_ app: XCUIApplication) {
    send(app, "Audit the error handling and the tests in parallel.")
    XCTAssertTrue(
      showsText("No unchecked errors", in: app, timeout: 45),
      "The first child session should report while the second still runs")
    dismissKeyboard(app)
    pause()
    capture("04-child-sessions", in: app)
    XCTAssertTrue(
      showsText("Both audits are done", in: app, timeout: 45),
      "The delegate turn should finish before the list shot")
  }

  @MainActor
  private func syncAcrossDevices(_ app: XCUIApplication) {
    openSettings(app)
    let toggle = app.switches["sync-toggle"].firstMatch
    XCTAssertTrue(scrollSettings(app, to: toggle), "Settings should offer cross-device sync")
    if toggle.switches.firstMatch.exists {
      toggle.switches.firstMatch.tap()
    } else {
      toggle.tap()
    }
    let syncNow = app.buttons["sync-now-button"].firstMatch
    XCTAssertTrue(scrollSettings(app, to: syncNow), "Turning sync on should offer Sync now")
    _ = scrollSettings(app, to: app.staticTexts["Your record"].firstMatch)
    XCTAssertTrue(syncNow.isHittable, "Sync now should stay on screen above the record section")
    syncNow.tap()
    XCTAssertTrue(
      showsText("Synced.", in: app, timeout: 30),
      "Sync now should reach the mock server's segment store")
    #if os(iOS)
      let done = app.buttons["Done"].firstMatch
      let top = done.exists ? done.frame.maxY + 100 : app.frame.height
      for _ in 0..<4 where toggle.exists && toggle.frame.minY > top {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.6))
          .press(
            forDuration: 0.05,
            thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)))
        pause(0.6)
      }
    #endif
    pause(1.5)
    capture("07-sync", in: app)
    closeSettings(app)
  }

  @MainActor
  private func scrollSettings(_ app: XCUIApplication, to element: XCUIElement) -> Bool {
    for _ in 0..<30 {
      if element.exists, element.isHittable { return true }
      #if os(macOS)
        app.windows.firstMatch.scroll(byDeltaX: 0, deltaY: -300)
      #else
        let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        let end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45))
        start.press(forDuration: 0.05, thenDragTo: end)
      #endif
      pause(0.6)
    }
    return element.exists && element.isHittable
  }

  @MainActor
  private func reopenConversation(_ app: XCUIApplication, containing needle: String) {
    leaveConversation(app)
    let row = app.staticTexts.matching(NSPredicate(format: "label CONTAINS[c] %@", needle))
      .firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 15), "The list should hold \(needle)")
    row.tap()
    XCTAssertTrue(app.chatComposer.waitForExistence(timeout: 15), "The row should open")
  }

  @MainActor
  private func pair(_ app: XCUIApplication, with url: String) {
    leaveConversation(app)
    openSettings(app)
    let pairEntry = app.buttons["add-server-button"].firstMatch
    XCTAssertTrue(pairEntry.waitForExistence(timeout: 10), "Settings should offer Add a server")
    pairEntry.tap()
    let field = app.descendants(matching: .any)["pairing-blob-field"].firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 10), "Pairing should show the paste field")
    field.tapAndType(url, in: app)
    app.buttons["pair-button"].firstMatch.tap()
    let reachable = app.staticTexts["Reachable"].firstMatch
    XCTAssertTrue(reachable.waitForExistence(timeout: 15), "The mock should answer the probe")
    reachable.tap()
    let use = app.buttons["use-server-button"].firstMatch
    XCTAssertTrue(
      app.swipeUpUntilHittable(use, from: reachable), "The sheet should scroll to Use this server")
    use.tap()
    _ = use.waitForNonExistence(timeout: 10)
    closeSettings(app)
    pause()
  }

  @discardableResult
  private func brought(_ app: XCUIApplication) -> XCUIApplication {
    #if os(macOS)
      app.activate()
      XCTAssertTrue(
        app.wait(for: .runningForeground, timeout: 20),
        "The Mac app should come to the front before the runner drives it")
      if app.windows.firstMatch.waitForExistence(timeout: 20) {
        app.windows.firstMatch.click()
      }
    #endif
    return app
  }

  @MainActor
  private func showsText(
    _ needle: String, in app: XCUIApplication, timeout: TimeInterval = 30
  ) -> Bool {
    #if os(macOS)
      let deadline = Date().addingTimeInterval(timeout)
      repeat {
        for scope in [app.staticTexts, app.textViews, app.cells] {
          for key in ["label", "value"] {
            let match = NSPredicate(format: "\(key) CONTAINS[c] %@", needle)
            if scope.matching(match).firstMatch.exists { return true }
          }
        }
        Thread.sleep(forTimeInterval: 0.5)
      } while Date() < deadline
      return false
    #else
      return app.staticTexts.matching(NSPredicate(format: "label CONTAINS[c] %@", needle))
        .firstMatch.waitForExistence(timeout: timeout)
    #endif
  }

  override func record(_ issue: XCTIssue) {
    keep(XCUIScreen.main.screenshot(), named: "failure")
    if let directory = ProcessInfo.processInfo.environment["WHELK_CAPTURE_DIR"] {
      let file = URL(fileURLWithPath: directory).appendingPathComponent("failure.txt")
      try? XCUIApplication().debugDescription.write(to: file, atomically: true, encoding: .utf8)
    }
    super.record(issue)
  }

  private func capture(_ name: String, in app: XCUIApplication) {
    #if os(macOS)
      keep(app.windows.firstMatch.screenshot(), named: name)
    #else
      let screens = XCUIScreen.screens
      for (index, screen) in screens.enumerated() {
        keep(screen.screenshot(), named: screens.count > 1 ? "\(name)-display\(index)" : name)
      }
    #endif
  }

  private func keep(_ screenshot: XCUIScreenshot, named name: String) {
    let shot = XCTAttachment(screenshot: screenshot)
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
    guard let directory = ProcessInfo.processInfo.environment["WHELK_CAPTURE_DIR"] else { return }
    let file = URL(fileURLWithPath: directory).appendingPathComponent("\(name).png")
    try? screenshot.pngRepresentation.write(to: file)
  }

  private func openSettings(_ app: XCUIApplication) {
    #if os(macOS)
      app.typeKey(",", modifierFlags: .command)
      XCTAssertTrue(
        app.windows.count > 1
          || app.staticTexts["Appearance"].firstMatch.waitForExistence(timeout: 15),
        "Command comma should open the Settings scene")
    #else
      revealSidebar(app)
      let settings = app.buttons["Settings"].firstMatch
      XCTAssertTrue(
        settings.waitForExistence(timeout: 20),
        "The list header should carry Settings. RootView sets that accessibility label.")
      settings.tap()
      XCTAssertTrue(
        app.buttons["Done"].firstMatch.waitForExistence(timeout: 15),
        "Settings should open on its own sheet")
    #endif
  }

  private func closeSettings(_ app: XCUIApplication) {
    #if os(macOS)
      app.typeKey("w", modifierFlags: .command)
    #else
      let done = app.buttons["Done"].firstMatch
      if done.waitForExistence(timeout: 5) { done.tap() }
      _ = done.waitForNonExistence(timeout: 10)
    #endif
  }

  private func pause(_ seconds: TimeInterval = 1.2) {
    Thread.sleep(forTimeInterval: seconds)
  }

  private func dismissKeyboard(_ app: XCUIApplication) {
    #if os(iOS)
      guard app.keyboards.firstMatch.exists else { return }
      let header = app.descendants(matching: .any)["armed-header"].firstMatch
      if header.exists {
        app.coordinate(withNormalizedOffset: .zero)
          .withOffset(CGVector(dx: header.frame.minX + 12, dy: header.frame.maxY + 12)).tap()
      } else {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
      }
      _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)
    #endif
  }

  private func replaceText(in field: XCUIElement, with text: String, app: XCUIApplication) {
    #if os(macOS)
      field.click()
      field.typeKey("a", modifierFlags: .command)
    #else
      field.tap()
      _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)
      field.press(forDuration: 1.0)
      let selectAll = app.menuItems["Select All"].firstMatch
      XCTAssertTrue(
        selectAll.waitForExistence(timeout: 5), "A long press should offer Select All")
      selectAll.tap()
    #endif
    field.typeText(XCUIKeyboardKey.delete.rawValue)
    XCTAssertEqual(
      (field.value as? String) ?? "", "", "The field should be empty before the new text")
    field.typeText(text)
  }

  private func openNewChat(_ app: XCUIApplication) {
    dismissKeyboard(app)
    let newChat = app.buttons["New chat"].firstMatch
    revealSidebar(app)
    XCTAssertTrue(newChat.waitForExistence(timeout: 20), "The list should offer New chat")
    newChat.tap()
    #if os(iOS)
      let menuItem = app.buttons["New Chat"].firstMatch
      if menuItem.waitForExistence(timeout: 2) { menuItem.tap() }
    #endif
    XCTAssertTrue(
      app.descendants(matching: .any)["empty-transcript-notice"].firstMatch.waitForExistence(
        timeout: 15),
      "New chat should open an empty conversation")
  }

  @MainActor
  private func send(_ app: XCUIApplication, _ prompt: String) {
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 15), "A conversation should offer a composer")
    composer.tapAndType(prompt, in: app)
    let send = app.buttons["Send"].firstMatch
    XCTAssertTrue(send.waitForExistence(timeout: 15), "The composer should offer Send")
    expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: send)
    waitForExpectations(timeout: 15)
    send.tap()
  }

  @MainActor
  private func leaveConversation(_ app: XCUIApplication) {
    if app.buttons["New chat"].firstMatch.isHittable {
      pause()
      return
    }
    app.returnToConversationList()
    revealSidebar(app)
    pause()
  }

  private func revealSidebar(_ app: XCUIApplication) {
    let showSidebar = app.buttons["Show Sidebar"].firstMatch
    guard !app.buttons["New chat"].firstMatch.isHittable, showSidebar.waitForExistence(timeout: 3)
    else { return }
    showSidebar.tap()
    _ = app.buttons["New chat"].firstMatch.waitForExistence(timeout: 5)
  }
}
