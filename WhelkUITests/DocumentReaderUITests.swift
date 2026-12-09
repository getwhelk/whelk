import XCTest

final class DocumentReaderUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
  func testADocumentCardOpensTheReaderWithEachRevision() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset", "-whelk-seed-server", mockServerURL, "-whelk-seed-model", "seed-model",
      "-whelk-seed-document",
    ]
    app.launchAndSettle()

    let seeded = app.staticTexts["Seeded document"].firstMatch
    XCTAssertTrue(seeded.waitForExistence(timeout: 10), "The seeded conversation is listed")
    seeded.tap()

    let card = app.buttons["document-card"].firstMatch
    XCTAssertTrue(card.waitForExistence(timeout: 10), "The reply carries its document card")
    card.tap()

    let revisions = app.descendants(matching: .any)["document-revisions"].firstMatch
    XCTAssertTrue(revisions.waitForExistence(timeout: 10), "The reader opens on a revision")
    XCTAssertTrue(revisions.label.contains("2"), "The reader opens on the latest revision")
    app.buttons["Changes"].firstMatch.tap()
    XCTAssertTrue(
      app.staticTexts["Day two: Foz."].firstMatch.waitForExistence(timeout: 5),
      "Changes shows the line that the second revision added")
  }
}
