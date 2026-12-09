import XCTest

final class AccessibilityAuditUITests: XCTestCase {

  #if os(iOS)
    private static let auditTypes: XCUIAccessibilityAuditType = [
      .sufficientElementDescription, .elementDetection, .trait,
    ]
    private static let chatTypes: XCUIAccessibilityAuditType = auditTypes.union(.hitRegion)
    private static let sheetOverContentTypes: XCUIAccessibilityAuditType = [
      .sufficientElementDescription, .trait,
    ]
  #else
    private static let auditTypes: XCUIAccessibilityAuditType = [
      .sufficientElementDescription, .elementDetection,
    ]
    private static let chatTypes = auditTypes
    private static let sheetOverContentTypes: XCUIAccessibilityAuditType = [
      .sufficientElementDescription
    ]
  #endif

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testTheSetupFlowPassesTheAccessibilityAudit() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset"]
    app.launchAndSettle()

    for (index, step) in XCUIApplication.setupFlowSteps.enumerated() {
      XCTAssertTrue(
        app.staticTexts[step.title].firstMatch.waitForExistence(timeout: 10),
        "Setup flow step \(index + 1) should be titled \"\(step.title)\"")
      try audit(app)
      if let answer = step.answer {
        app.buttons[answer].firstMatch.tap()
      }
      let isLast = index == XCUIApplication.setupFlowSteps.count - 1
      app.buttons[isLast ? "Open Whelk" : "Continue"].firstMatch.tap()
    }
  }

  @MainActor
  func testTheListAChatAndSettingsPassTheAccessibilityAudit() throws {
    let app = try XCUIApplication.launchedWithMockServer()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(newChat.waitForExistence(timeout: 5), "Main UI should offer New chat")
    try audit(app)

    newChat.tap()
    let composer = app.chatComposer
    XCTAssertTrue(composer.waitForExistence(timeout: 5), "Composer should appear")
    composer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()
    let reply = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).firstMatch
    XCTAssertTrue(reply.waitForExistence(timeout: 60), "The reply should stream in")
    dismissKeyboard(app, tapping: reply)
    try audit(app, for: Self.chatTypes)

    if !app.buttons["Settings"].firstMatch.exists {
      app.navigationBars.buttons.element(boundBy: 0).tap()
    }
    let settings = app.buttons["Settings"].firstMatch
    XCTAssertTrue(settings.waitForExistence(timeout: 5), "Settings should be reachable")
    settings.tap()
    XCTAssertTrue(
      app.buttons["Done"].firstMatch.waitForExistence(timeout: 5), "Settings should open")
    try audit(app, for: Self.sheetOverContentTypes)
  }

  @MainActor
  func testArmingPassesTheAccessibilityAudit() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset", "-agentServerURL", mockServerURL]
    app.launchAndSettle()

    let armEntry = app.buttons["Add a workspace"].firstMatch
    XCTAssertTrue(armEntry.waitForExistence(timeout: 10), "A Work-only install should offer arming")
    armEntry.tap()
    let armAndGo = app.buttons["arm-and-go-button"].firstMatch
    XCTAssertTrue(armAndGo.waitForExistence(timeout: 10), "The arm sheet should present")
    try audit(app)

    expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: armAndGo)
    waitForExpectations(timeout: 30)
    armAndGo.tap()
    let armedHeader = app.descendants(matching: .any)["armed-header"].firstMatch
    XCTAssertTrue(armedHeader.waitForExistence(timeout: 45), "The armed header should appear")
    dismissKeyboard(app, tapping: app.descendants(matching: .any)["empty-transcript-notice"])
    try audit(app)
  }

  @MainActor
  private func dismissKeyboard(_ app: XCUIApplication, tapping element: XCUIElement) {
    guard app.keyboards.firstMatch.exists else { return }
    element.firstMatch.tap()
    _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)
  }

  @MainActor
  private func audit(
    _ app: XCUIApplication, for types: XCUIAccessibilityAuditType = auditTypes
  ) throws {
    try app.performAccessibilityAudit(for: types)
  }
}
