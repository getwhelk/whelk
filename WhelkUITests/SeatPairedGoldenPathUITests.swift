import XCTest

/// The seat-pair golden path, end to end: a device paired to a Whelk Server by
/// seat must open a chat on New Chat and carry a message to a reply. WHK-1827
/// shipped a dead New Chat button on this exact path because nothing drove it.
/// The test seeds a seat-paired state with -whelk-seed-seat and runs against the
/// mock server, so a regression on the headline flow fails the nightly.
@MainActor
final class SeatPairedGoldenPathUITests: XCTestCase {
  func testASeatPairedClientOpensAChatAndRoundTripsAMessage() throws {
    let model = try mockServerFirstModel()
    let app = XCUIApplication()
    app.launchArguments = [
      "-whelk-reset",
      "-whelk-seed-server", mockServerURL,
      "-whelk-seed-model", model,
      "-whelk-seed-seat",
    ]
    app.launchAndSettle()

    let newChat = app.buttons["New chat"].firstMatch
    XCTAssertTrue(
      newChat.waitForExistence(timeout: 20), "A seat-paired client must offer New chat")
    newChat.tap()

    // A cold launch with a seeded seat plus a first New Chat can thrash the
    // simulator under build load, so give the composer room. A real dead end
    // never shows it, so a longer wait cannot hide one.
    let composer = app.chatComposer
    XCTAssertTrue(
      composer.waitForExistence(timeout: 30),
      "New Chat on a seat-paired hub must open a usable conversation, not a dead end")
    composer.tap()
    _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)

    composer.tapAndType("Tell me about Whelk", in: app)
    app.buttons["Send"].firstMatch.tap()

    let sent = app.staticTexts["Tell me about Whelk"].firstMatch
    XCTAssertTrue(
      sent.waitForExistence(timeout: 10), "The sent message must stay in the open transcript")

    let streamed = app.staticTexts.matching(
      NSPredicate(format: "label CONTAINS %@", "hardware you own")
    ).firstMatch
    XCTAssertTrue(
      streamed.waitForExistence(timeout: 60),
      "A message sent on the seat-paired hub must round-trip to a reply")
  }
}
