import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Move offer in the app")
@MainActor
struct MoveOfferTests {
  @Test("a cloud answer with only a cloud key shows the offer, and a dismiss hides it")
  func dismissHidesTheOffer() async {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()

    #expect(
      MoveOffer.shows(
        answeredByCloud: true, servers: [.anthropic],
        dismissed: environment.moveOfferDismissed))

    environment.dismissMoveOffer()

    #expect(
      !MoveOffer.shows(
        answeredByCloud: true, servers: [.anthropic],
        dismissed: environment.moveOfferDismissed))
  }

  @Test("a configured server hides the offer")
  func aServerHidesTheOffer() async {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()

    #expect(
      !MoveOffer.shows(
        answeredByCloud: true, servers: [.anthropic, .whelkHub],
        dismissed: environment.moveOfferDismissed))
  }
}
