import Testing

@testable import WhelkKit

@Suite("Move offer")
struct MoveOfferTests {
  @Test func aCloudAnswerWithOnlyACloudKeyShowsTheOffer() {
    #expect(MoveOffer.shows(answeredByCloud: true, servers: [.anthropic], dismissed: false))
    #expect(MoveOffer.shows(answeredByCloud: true, servers: [], dismissed: false))
  }

  @Test func dismissingHidesTheOffer() {
    #expect(!MoveOffer.shows(answeredByCloud: true, servers: [.anthropic], dismissed: true))
  }

  @Test func aConfiguredLocalOrLanServerHidesTheOffer() {
    #expect(
      !MoveOffer.shows(
        answeredByCloud: true, servers: [.anthropic, .openAICompat], dismissed: false))
    #expect(!MoveOffer.shows(answeredByCloud: true, servers: [.whelkHub], dismissed: false))
  }

  @Test func aLocalAnswerShowsNoOffer() {
    #expect(!MoveOffer.shows(answeredByCloud: false, servers: [.anthropic], dismissed: false))
  }
}
