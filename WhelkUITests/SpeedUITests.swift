import XCTest

final class SpeedUITests: XCTestCase {
  private static let subsystem = "app.whelk.Whelk"
  private static let category = "speed"
  private static let longConversationMessages = 2000

  override func setUpWithError() throws {
    continueAfterFailure = false
    try XCTSkipUnless(
      ProcessInfo.processInfo.environment["WHELK_SPEED"] == "1",
      "The speed measurements run only when asked for. See docs/qa.md.")
  }

  private func signpost(_ name: String) -> XCTOSSignpostMetric {
    XCTOSSignpostMetric(subsystem: Self.subsystem, category: Self.category, name: name)
  }

  private var serverURL: String {
    ProcessInfo.processInfo.environment["WHELK_SPEED_MOCK_URL"] ?? mockServerURL
  }

  private func firstModel() throws -> String {
    let models = try Data(contentsOf: XCTUnwrap(URL(string: "\(serverURL)/v1/models")))
    let body = try XCTUnwrap(JSONSerialization.jsonObject(with: models) as? [String: Any])
    let list = try XCTUnwrap(body["data"] as? [[String: Any]])
    return try XCTUnwrap(
      list.first?["id"] as? String, "\(serverURL)/v1/models listed no model to seed")
  }

  private func seededApp(longConversation: Bool) throws -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", serverURL,
      "-whelk-seed-model", try firstModel(),
    ]
    if longConversation {
      app.launchArguments += [
        "-whelk-seed-long-conversation", String(Self.longConversationMessages),
      ]
    }
    return app
  }

  private func openLongConversation(in app: XCUIApplication) {
    let row = app.staticTexts["Long conversation"].firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 60), "the seeded conversation should be listed")
    row.tap()
    let message = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "The record keeps every word")
    ).firstMatch
    XCTAssertTrue(message.waitForExistence(timeout: 60), "the seeded messages should show")
  }

  @MainActor
  func testLaunch() throws {
    let app = try seededApp(longConversation: false)
    measure(metrics: [XCTApplicationLaunchMetric(), signpost("OpenRecord")]) {
      app.launchAndSettle()
      app.terminate()
    }
  }

  @MainActor
  func testLaunchOnTheRecord() throws {
    let app = XCUIApplication()
    app.launchAndSettle()
    app.terminate()
    measure(metrics: [XCTApplicationLaunchMetric(), signpost("OpenRecord")]) {
      app.launchAndSettle()
      app.terminate()
    }
  }

  @MainActor
  func testOpenALongConversation() throws {
    let app = try seededApp(longConversation: true)
    let options = XCTMeasureOptions()
    options.invocationOptions = [.manuallyStart, .manuallyStop]
    measure(metrics: [signpost("OpenConversation"), signpost("MarkdownParse")], options: options) {
      app.launchAndSettle()
      let row = app.staticTexts["Long conversation"].firstMatch
      XCTAssertTrue(row.waitForExistence(timeout: 60), "the seeded conversation should be listed")
      startMeasuring()
      openLongConversation(in: app)
      stopMeasuring()
      app.terminate()
    }
  }

  @MainActor
  func testFrameTimeWhileALongReplyStreams() throws {
    let app = try seededApp(longConversation: true)
    let options = XCTMeasureOptions()
    options.invocationOptions = [.manuallyStart, .manuallyStop]
    options.iterationCount = 3
    measure(
      metrics: [signpost("FlushToFrame"), signpost("MarkdownParse"), XCTClockMetric()],
      options: options
    ) {
      app.launchAndSettle()
      openLongConversation(in: app)
      let composer = app.chatComposer
      XCTAssertTrue(composer.waitForExistence(timeout: 30), "the composer should show")
      composer.tap()
      composer.typeExactlyOnOneLine("!long", in: app)
      let send = app.buttons["Send"].firstMatch
      XCTAssertTrue(send.waitForExistence(timeout: 30), "the Send button should show")
      startMeasuring()
      send.tap()
      XCTAssertTrue(
        app.buttons["Stop generating"].firstMatch.waitForExistence(timeout: 30),
        "the reply should start streaming")
      XCTAssertTrue(
        app.buttons["Send"].firstMatch.waitForExistence(timeout: 300),
        "the long reply should finish")
      stopMeasuring()
      app.terminate()
    }
  }
}
