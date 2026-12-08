import Foundation
import Testing

@testable import WhelkKit

@Suite("Outbox fold fixture")
struct OutboxFoldFixtureTests {
  private struct Fixture: Decodable {
    struct Fold: Decodable {
      let log: [SessionEvent]
      let queued: [[String: String]]
    }
    let folds: [Fold]
  }

  @Test("the Swift fold keeps a failed or held follow-up in place, as the core does")
  func foldMatchesTheCore() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "outbox", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing the shared outbox fixture"
    )
    let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    #expect(fixture.folds.count == 1, "the shared outbox fixture changed; update all three suites")
    for fold in fixture.folds {
      let folded = ConversationProjection.reduce(fold.log).queuedPrompts.map {
        ["id": $0.id.rawValue, "state": $0.state.rawValue]
      }
      #expect(folded == fold.queued)
    }
  }
}
