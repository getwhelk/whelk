import XCTest

final class SetupFlowUITests: XCTestCase {

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  private func tapChoice(_ title: String, in app: XCUIApplication) {
    let row = app.buttons.matching(
      NSPredicate(format: "label CONTAINS %@", title)
    ).firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 5), "The flow should offer \"\(title)\"")
    row.tap()
  }

  @MainActor
  private func launched() -> XCUIApplication {
    let app = XCUIApplication()
    // The iOS simulator reports Apple Intelligence available, which pre-arms
    // the on-device default. These tests exercise the no-pre-arm flow, so force
    // the device model off for a deterministic answer step; the pre-armed path
    // has its own test that forces it on.
    app.launchArguments = ["-whelk-reset", "-whelk-force-off-device-setup"]
    app.launchAndSettle()
    return app
  }

  @MainActor
  private func launchedOnTheAnswerStep() -> XCUIApplication {
    let app = launched()
    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run should open on the welcome"
    )
    app.buttons["Continue"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Choose how Whelk answers"].firstMatch.waitForExistence(timeout: 10),
      "The welcome should lead to the answer step"
    )
    return app
  }

  @MainActor
  func testFirstRunOpensOnTheFlowAndFinishesIntoTheApp() throws {
    let app = launched()

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run should open on the one setup flow"
    )

    app.completeSetupFlow()

    XCTAssertTrue(
      app.chatComposer.waitForExistence(timeout: 10),
      "Finishing the flow lands in a first-run chat, not on a second onboarding screen"
    )
    XCTAssertEqual(
      app.chatComposer.value as? String,
      "Explain what stays on this machine, and what leaves it.",
      "The first-run chat seeds the example prompt into the composer, not an empty chat"
    )
    XCTAssertFalse(
      app.staticTexts["Your private AI"].exists,
      "The flow should be gone once it is finished"
    )
  }

  @MainActor
  func testTheWelcomeStepShowsEverythingWithoutScrolling() throws {
    let app = launched()

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run opens on the welcome step"
    )

    let lastSection = app.staticTexts.matching(
      NSPredicate(
        format: "label CONTAINS %@", "Nothing leaves this device until you test a server you named"
      )
    ).firstMatch
    XCTAssertTrue(
      lastSection.waitForExistence(timeout: 5),
      "The welcome step's last section is present"
    )

    let advance = app.buttons["Continue"].firstMatch
    XCTAssertTrue(advance.waitForExistence(timeout: 5), "The welcome step offers Continue")

    XCTAssertTrue(
      lastSection.isHittable,
      "The last section shows at once, not clipped or off screen behind the Continue control"
    )
    XCTAssertTrue(advance.isHittable, "The Continue control shows at once")
    XCTAssertLessThanOrEqual(
      lastSection.frame.maxY, advance.frame.minY,
      "The last section sits above the Continue control, never behind it"
    )
  }

  @MainActor
  func testBackIsHiddenOnTheFirstStepAndReturnsFromTheSecond() throws {
    let app = launched()

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "The flow should open on its first step"
    )
    XCTAssertFalse(
      app.buttons["Back"].exists,
      "There is nowhere to go back to from the first step"
    )

    app.buttons["Continue"].firstMatch.tap()

    let second = app.staticTexts["Choose how Whelk answers"].firstMatch
    XCTAssertTrue(second.waitForExistence(timeout: 5), "Continue should reach the answer step")

    let back = app.buttons["Back"].firstMatch
    XCTAssertTrue(back.waitForExistence(timeout: 5), "Back should appear once there is a way back")
    back.tap()

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 5),
      "Back should return to the step before it"
    )
  }

  @MainActor
  func testTheAnswerStepLeadsWithTheServer() throws {
    let app = launchedOnTheAnswerStep()

    let frontDoor = app.buttons["setup-pair-button"].firstMatch
    XCTAssertTrue(
      frontDoor.waitForExistence(timeout: 5),
      "Whelk Server leads the step through one scan-or-paste front door, not a radio list"
    )
    let providerDirect = app.buttons["setup-provider-direct-choice"].firstMatch
    XCTAssertTrue(
      providerDirect.waitForExistence(timeout: 5),
      "The other ways to answer stay available, below the server"
    )
    let cloudKey = app.buttons["setup-cloud-key-choice"].firstMatch
    XCTAssertTrue(cloudKey.exists, "A badged cloud key stays an option, below the server")

    XCTAssertLessThan(
      frontDoor.frame.minY, providerDirect.frame.minY,
      "The one front door is the primary choice. The other ways stay optional, below it."
    )
  }

  @MainActor
  func testContinueWaitsForAnAnswer() throws {
    let app = launchedOnTheAnswerStep()

    let advance = app.buttons["Continue"].firstMatch
    XCTAssertTrue(advance.waitForExistence(timeout: 5), "The step offers Continue either way")
    XCTAssertFalse(
      advance.isEnabled,
      "Continue must wait for an answer, or it writes a kind nobody picked"
    )

    app.buttons["setup-provider-direct-choice"].firstMatch.tap()
    XCTAssertTrue(advance.isEnabled, "Choosing answers the step, so Continue opens")
  }

  @MainActor
  func testThePreArmedDeviceModelNeedsNoTap() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset", "-whelk-force-on-device-setup"]
    app.launchAndSettle()

    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run opens on the welcome"
    )
    app.buttons["Continue"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Choose how Whelk answers"].firstMatch.waitForExistence(timeout: 10),
      "The welcome leads to the answer step"
    )

    // The device model has nothing to review, so the answer step finishes into
    // the chat: welcome Continue, then Open Whelk. Two taps, no typing.
    let open = app.buttons["Open Whelk"].firstMatch
    XCTAssertTrue(
      open.waitForExistence(timeout: 5),
      "With the device model pre-armed, the answer step finishes, so Continue is Open Whelk"
    )
    XCTAssertTrue(open.isEnabled, "The pre-armed answer is complete, so the finish is ready")
    open.tap()
    XCTAssertTrue(
      app.chatComposer.waitForExistence(timeout: 10),
      "Two taps from first launch land in the first chat, with no typing"
    )
  }

  @MainActor
  func testAnAddressChoiceOffersAFieldThatSaysWhatItCosts() throws {
    let app = launchedOnTheAnswerStep()

    let field = app.descendants(matching: .any)["setup-address-field"].firstMatch
    XCTAssertFalse(
      field.exists,
      "The address field belongs to a choice, so it is not on screen before one is made"
    )

    tapChoice("Use a model server or provider directly", in: app)
    XCTAssertTrue(
      field.waitForExistence(timeout: 5),
      "A model server reached by address needs the field"
    )

    let notice = app.staticTexts["server-exposure-warning"].firstMatch
    XCTAssertFalse(notice.exists, "an empty field is not something to warn about")

    field.typeExactlyOnOneLine("http://mac-studio.local:41235", in: app)
    XCTAssertFalse(
      notice.waitForExistence(timeout: 2),
      "a LAN address is the ordinary setup and must stay quiet"
    )

    field.typeExactlyOnOneLine("http://agent.example.com:41235", in: app)
    XCTAssertTrue(
      notice.waitForExistence(timeout: 5),
      "a public cleartext address is refused before it is used, so it is said here"
    )
  }

  @MainActor
  func testTheCloudKeyPathAsksForAKeyAndSaysWherePromptsGo() throws {
    let app = launchedOnTheAnswerStep()

    app.buttons["setup-cloud-key-choice"].firstMatch.tap()

    let keyField = app.secureTextFields["setup-cloud-key-field"].firstMatch
    XCTAssertTrue(
      keyField.waitForExistence(timeout: 5),
      "The cloud key choice asks for the key in place"
    )
    XCTAssertTrue(
      app.staticTexts.matching(
        NSPredicate(format: "label CONTAINS %@", "sends your prompts to Anthropic")
      ).firstMatch.exists,
      "A cloud exit must say where the prompts go, on the turn it is chosen"
    )

    let advance = app.buttons["Continue"].firstMatch
    XCTAssertFalse(
      advance.isEnabled,
      "A cloud row with no key answers nothing, so Continue waits for the key"
    )

    keyField.tapAndType("sk-ant-test-key", in: app)
    XCTAssertTrue(advance.isEnabled, "With a key, the cloud answer is complete")
  }

  @MainActor
  func testOniPhoneTheLocalServerChoiceIsNotOffered() throws {
    let app = launchedOnTheAnswerStep()

    XCTAssertFalse(
      app.buttons.matching(
        NSPredicate(format: "label CONTAINS %@", "on this machine")
      ).firstMatch.exists,
      "iOS cannot run a server, so the local option must not be offered"
    )
  }

  @MainActor
  func testTheReviewReadsBackTheAnswerAndNotesTheDefaults() throws {
    let app = launchedOnTheAnswerStep()

    app.buttons["setup-cloud-key-choice"].firstMatch.tap()
    let keyField = app.secureTextFields["setup-cloud-key-field"].firstMatch
    XCTAssertTrue(keyField.waitForExistence(timeout: 5), "the cloud key choice needs its field")
    keyField.tapAndType("sk-ant-test-key", in: app)

    app.buttons["Continue"].firstMatch.tap()

    XCTAssertTrue(
      app.staticTexts["Start your first conversation"].firstMatch.waitForExistence(timeout: 5),
      "Continue should reach the review"
    )
    XCTAssertTrue(
      app.staticTexts.matching(
        NSPredicate(format: "label CONTAINS %@", "Anthropic")
      ).firstMatch.waitForExistence(timeout: 5),
      "The review reads back the answer that was chosen"
    )
    XCTAssertTrue(
      app.staticTexts.matching(
        NSPredicate(format: "label CONTAINS %@", "recommended defaults")
      ).firstMatch.exists,
      "The review says the approval policy, default model and routing use defaults, set in Settings"
    )
  }
}
