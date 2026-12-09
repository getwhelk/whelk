import XCTest

extension XCUIApplication {
  var chatComposer: XCUIElement {
    descendants(matching: .any)["chat-composer"].firstMatch
  }

  func launchAndSettle(
    timeout: TimeInterval = 30, file: StaticString = #filePath, line: UInt = #line
  ) {
    launch()
    let screen = XCUIApplication(bundleIdentifier: "com.apple.springboard").frame
    let window = windows.firstMatch
    var last = CGRect.null
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
      let frame = window.exists ? window.frame : .null
      if frame == screen, frame == last { return }
      last = frame
      Thread.sleep(forTimeInterval: 0.2)
    }
    XCTFail(
      "The app window did not settle at full screen in \(Int(timeout)) seconds after launch. "
        + "The simulator is too slow, or the window opens at another size.",
      file: file, line: line)
  }
}

extension XCUIElement {
  var hasKeyboardFocus: Bool {
    (value(forKey: "hasKeyboardFocus") as? Bool) ?? false
  }

  /// Tap the field until the field itself holds keyboard focus, so a later
  /// typeText does not fail with "no keyboard focus". A global keyboard can be
  /// up for another field, and a single tap can miss on a field that moves as
  /// the keyboard animates in, so this checks this field's own focus and
  /// retries.
  func focusForTyping(in app: XCUIApplication, settle: TimeInterval = 5, taps: Int = 3) {
    for _ in 1...taps {
      if hasKeyboardFocus { return }
      tap()
      let deadline = Date().addingTimeInterval(settle)
      while Date() < deadline {
        if hasKeyboardFocus { return }
        _ = app.keyboards.firstMatch.waitForExistence(timeout: 0.25)
      }
    }
  }

  func tapAndType(_ text: String, in app: XCUIApplication, settle: TimeInterval = 5) {
    focusForTyping(in: app, settle: settle)
    typeText(text)
  }

  func typeExactlyOnOneLine(
    _ text: String, in app: XCUIApplication, settle: TimeInterval = 5, attempts: Int = 3,
    file: StaticString = #filePath, line: UInt = #line
  ) {
    focusForTyping(in: app, settle: settle)
    var held = ""
    for _ in 1...attempts {
      guard let prompt = promptOnceEmptied(in: app, settle: settle) else {
        held = (value as? String) ?? ""
        continue
      }
      if prompt == text {
        XCTFail(
          "The field reads back \"\(text)\" while it is empty, because that is its "
            + "prompt, so typing it cannot be told from typing nothing. Give this "
            + "test a value the prompt does not already spell.",
          file: file, line: line)
        return
      }
      typeText(text)
      held = (value as? String) ?? ""
      if held == text { return }
    }
    XCTFail(
      "The field holds \"\(held)\" after \(attempts) attempts at typing \"\(text)\". "
        + "Either a keystroke went missing, or the field could not be emptied "
        + "first, which leaves the caret rather than the typing at fault.",
      file: file, line: line)
  }

  func caretToEndOfOneLine() {
    coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
  }

  func promptOnceEmptied(in app: XCUIApplication, settle: TimeInterval = 5, rounds: Int = 4)
    -> String?
  {
    var previous = (value as? String) ?? ""
    var waited = false
    for _ in 1...rounds {
      caretToEndOfOneLine()
      if !waited {
        _ = app.keyboards.firstMatch.waitForExistence(timeout: settle)
        waited = true
      }
      typeText(XCUIKeyboardKey.delete.rawValue)
      let probed = (value as? String) ?? ""
      if probed == previous { return previous }
      if probed.isEmpty { return probed }
      typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: probed.count))
      previous = (value as? String) ?? ""
      if previous.isEmpty { return previous }
    }
    return nil
  }
}

let mockServerURL = "http://127.0.0.1:41234"

func mockServerFirstModel() throws -> String {
  struct MockUnreachable: Error, LocalizedError, CustomStringConvertible {
    let underlying: Error
    let secondOpinion: String
    var description: String {
      "the mock server is not answering on \(mockServerURL). Start it: "
        + "scripts/mock-server.sh start "
        + "(\(underlying)). \(secondOpinion)"
    }
    var errorDescription: String? { description }
  }

  func mockStillAnswers() -> String {
    var request = URLRequest(url: URL(string: "\(mockServerURL)/__fingerprint")!)
    request.timeoutInterval = 3
    let session = URLSession(configuration: .ephemeral)
    defer { session.finishTasksAndInvalidate() }
    nonisolated(unsafe) var status = 0
    nonisolated(unsafe) var responded = false
    nonisolated(unsafe) var failure: Error?
    let started = Date()
    let done = DispatchSemaphore(value: 0)
    session.dataTask(with: request) { _, response, error in
      responded = error == nil && response != nil
      status = (response as? HTTPURLResponse)?.statusCode ?? 0
      failure = error
      done.signal()
    }.resume()
    if done.wait(timeout: .now() + 6) == .timedOut {
      return "Asked again straight after, on a fresh connection: no answer "
        + "within 6s either, so nothing on that port is answering this process."
    }
    let took = Int(Date().timeIntervalSince(started) * 1000)
    if responded && status == 200 {
      return "Asked again straight after, on a fresh connection: it answered "
        + "/__fingerprint 200 in \(took)ms, so the server was alive and its "
        + "event loop turning. The fault was that one request, not the server."
    }
    if responded {
      return "Asked again straight after, on a fresh connection: something on "
        + "that port answered \(status) in \(took)ms, so the loop turns and it "
        + "is not this mock. An older mock or a stale service is on 41234."
    }
    return "Asked again straight after, on a fresh connection: no answer "
      + "(\(failure.map(String.init(describing:)) ?? "no error and no response")), "
      + "so nothing on that port is answering this process."
  }
  struct MockServesNoModels: Error, LocalizedError, CustomStringConvertible {
    var description: String {
      "\(mockServerURL)/v1/models returned no model ids, so a seeded server "
        + "would have nothing to send to"
    }
    var errorDescription: String? { description }
  }
  struct NotTheModelsPayload: Error, LocalizedError, CustomStringConvertible {
    var description: String { "the body parsed but carries no `data` array of models" }
    var errorDescription: String? { description }
  }
  struct MockAnsweredWithSomethingElse: Error, LocalizedError, CustomStringConvertible {
    let underlying: Error
    var description: String {
      "\(mockServerURL)/v1/models answered, but not with JSON the mock would "
        + "send. Something else is on that port (\(underlying))"
    }
    var errorDescription: String? { description }
  }

  var request = URLRequest(url: URL(string: "\(mockServerURL)/v1/models")!)
  request.timeoutInterval = 5
  nonisolated(unsafe) var payload: Data?
  nonisolated(unsafe) var failure: Error?
  let done = DispatchSemaphore(value: 0)
  URLSession.shared.dataTask(with: request) { body, _, error in
    payload = body
    failure = error
    done.signal()
  }.resume()
  if done.wait(timeout: .now() + 10) == .timedOut {
    throw MockUnreachable(
      underlying: URLError(.timedOut), secondOpinion: mockStillAnswers())
  }
  if let failure {
    throw MockUnreachable(underlying: failure, secondOpinion: mockStillAnswers())
  }
  guard let data = payload else {
    throw MockUnreachable(
      underlying: URLError(.zeroByteResource), secondOpinion: mockStillAnswers())
  }
  let parsed: Any
  do {
    parsed = try JSONSerialization.jsonObject(with: data)
  } catch {
    throw MockAnsweredWithSomethingElse(underlying: error)
  }
  guard let body = parsed as? [String: Any],
    let models = body["data"] as? [[String: Any]]
  else {
    throw MockAnsweredWithSomethingElse(underlying: NotTheModelsPayload())
  }
  guard let first = models.first?["id"] as? String, !first.isEmpty else {
    throw MockServesNoModels()
  }
  return first
}

extension XCUIApplication {
  @MainActor
  func returnToConversationList() {
    let phoneBack = navigationBars.buttons["Whelk"].firstMatch
    if phoneBack.waitForExistence(timeout: 2) {
      phoneBack.tap()
      return
    }
    let barBack = buttons["BackButton"].firstMatch
    if barBack.exists { barBack.tap() }
  }

  @MainActor
  func swipeUpUntilHittable(
    _ element: XCUIElement, from anchor: XCUIElement, swipes: Int = 6
  ) -> Bool {
    if element.waitForExistence(timeout: 5), element.isHittable { return true }
    guard anchor.exists else { return false }
    let origin = coordinate(withNormalizedOffset: .zero)
    let start = origin.withOffset(CGVector(dx: anchor.frame.midX, dy: anchor.frame.midY))
    let end = start.withOffset(CGVector(dx: 0, dy: -min(300, anchor.frame.midY - 40)))
    for _ in 0..<swipes {
      start.press(forDuration: 0.05, thenDragTo: end)
      if element.exists, element.isHittable { return true }
    }
    return false
  }
}

extension XCUIApplication {
  struct SetupStep {
    let title: String
    let answer: String?

    var answered: SetupStep { SetupStep(title: title, answer: nil) }
  }

  static let setupWelcomeStep = SetupStep(title: "Your private AI", answer: nil)
  static let setupAnswerStep = SetupStep(
    title: "Choose how Whelk answers", answer: "setup-provider-direct-choice")
  static let setupReviewStep = SetupStep(
    title: "Start your first conversation", answer: nil)

  static let setupFlowSteps: [SetupStep] = [
    setupWelcomeStep, setupAnswerStep, setupReviewStep,
  ]

  @MainActor
  func completeSetupFlow(
    _ steps: [SetupStep]? = nil,
    file: StaticString = #filePath, line: UInt = #line
  ) {
    let steps = steps ?? Self.setupFlowSteps
    for (index, step) in steps.enumerated() {
      let heading = staticTexts[step.title].firstMatch
      XCTAssertTrue(
        heading.waitForExistence(timeout: 10),
        "Setup flow step \(index + 1) should be titled \"\(step.title)\"",
        file: file, line: line
      )

      if let identifier = step.answer {
        let answer = buttons[identifier].firstMatch
        XCTAssertTrue(
          answer.waitForExistence(timeout: 5),
          "Setup flow step \(index + 1) should offer \(identifier)",
          file: file, line: line
        )
        answer.tap()
      }

      let isLast = index == steps.count - 1
      let advance = buttons[isLast ? "Open Whelk" : "Continue"].firstMatch
      XCTAssertTrue(
        advance.waitForExistence(timeout: 5),
        "Setup flow step \(index + 1) should offer \(isLast ? "Open Whelk" : "Continue")",
        file: file, line: line
      )
      advance.tap()
    }
  }

  @MainActor
  static func launchedPastSetupFlow(
    file: StaticString = #filePath, line: UInt = #line
  ) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset"]
    app.launchAndSettle()
    app.completeSetupFlow(file: file, line: line)
    return app
  }

  static func launchedWithMockServer() throws -> XCUIApplication {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
    ]
    app.launchAndSettle()
    return app
  }

  @discardableResult
  func openSettings() -> Bool {
    let settings = buttons["Settings"].firstMatch
    guard settings.waitForExistence(timeout: 10) else { return false }
    settings.tap()
    return true
  }

  @discardableResult
  func openSettingsCategory(_ raw: String) -> Bool {
    guard openSettings() else { return false }
    let row = buttons["settings-category-\(raw)"].firstMatch
    guard row.waitForExistence(timeout: 10) else { return false }
    row.tap()
    return true
  }
}
