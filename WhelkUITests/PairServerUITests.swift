import XCTest

final class PairServerUITests: XCTestCase {

  private static let pairingBlobURL =
    "whelk://pair?blob=eyJ2ZXJzaW9uIjoxLCJ1cmxzIjpbImh0dHA6Ly8xMjcuMC4wLjE6NDEyMzQiXSwibmFtZSI6Ik1vY2sgV29yayBTZXJ2ZXIifQ"

  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  private func launchedOnTheAnswerStep() -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-whelk-reset"]
    app.launchAndSettle()
    XCTAssertTrue(
      app.staticTexts["Your private AI"].firstMatch.waitForExistence(timeout: 10),
      "First run should open on the one setup flow"
    )
    app.buttons["Continue"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Choose how Whelk answers"].firstMatch.waitForExistence(timeout: 10),
      "The welcome should lead to the answer step"
    )
    return app
  }

  @MainActor
  func testPairingIsOfferedInTheServerSectionOfTheOnePath() throws {
    let app = launchedOnTheAnswerStep()

    let pairButton = app.buttons["setup-pair-button"].firstMatch
    XCTAssertTrue(
      pairButton.waitForExistence(timeout: 5),
      "The one path offers pairing, so the retired onboarding picker is not needed"
    )

    let providerDirect = app.buttons["setup-provider-direct-choice"].firstMatch
    XCTAssertTrue(
      providerDirect.waitForExistence(timeout: 5),
      "the other ways to answer stay available, below the server")
    XCTAssertLessThan(
      pairButton.frame.minY, providerDirect.frame.minY,
      "Pairing a Whelk Server leads; the other ways to answer are below it"
    )
  }

  @MainActor
  func testPasteToPairReachesTheApp() throws {
    let app = launchedOnTheAnswerStep()

    app.buttons["setup-pair-button"].firstMatch.tap()

    let blobField = app.descendants(matching: .any)["pairing-blob-field"].firstMatch
    XCTAssertTrue(
      blobField.waitForExistence(timeout: 5), "The pair entry opens the paste field")
    blobField.tapAndType(Self.pairingBlobURL, in: app)

    app.buttons["pair-button"].firstMatch.tap()

    let useServer = app.buttons["use-server-button"].firstMatch
    XCTAssertTrue(
      useServer.waitForExistence(timeout: 10),
      "The mock server should answer the probe, revealing the apply button"
    )
    useServer.tap()

    XCTAssertTrue(
      app.buttons["projects-button"].firstMatch.waitForExistence(timeout: 10),
      "Pairing an agent server should be enough to reach the app"
    )
    XCTAssertFalse(
      app.staticTexts["Choose how Whelk answers"].exists,
      "The setup flow should be gone once a server is paired"
    )
  }
}
