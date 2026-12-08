import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Route continuity parity")
struct RouteContinuityTests {
  private let rows = [
    RosterRow(id: "cloud", kind: ServerKind.anthropic.rawValue),
    RosterRow(id: "runtime", kind: ServerKind.openAICompat.rawValue),
    RosterRow(id: "hub", kind: ServerKind.whelkHub.rawValue),
  ]

  @Test func theCoreReadsThisClientsReasonsAndKinds() throws {
    let offers = try #require(
      routeOffers(
        reason: ErrorReason.rateLimitedUntil.rawValue, retryAfter: 500, nowSeconds: 100,
        rows: rows, failed: "hub"))
    #expect(offers.continueOn == "runtime")
    #expect(offers.retryAt == 500)
    #expect(!offers.continueIsCloud)

    let cloud = routeOffers(
      reason: ErrorReason.serverUnreachable.rawValue, retryAfter: nil, nowSeconds: 0,
      rows: Array(rows.prefix(2)), failed: "runtime")
    #expect(cloud?.continueIsCloud == true)
    #expect(
      routeOffers(
        reason: ErrorReason.apiKeyRejected.rawValue, retryAfter: nil, nowSeconds: 0, rows: rows,
        failed: nil) == nil)
  }

  @Test func theRecapReadsThisClientsRoles() throws {
    let turns = [
      RecapTurn(role: Role.user.rawValue, text: "Plan a trip."),
      RecapTurn(role: Role.assistant.rawValue, text: "Three days."),
      RecapTurn(role: Role.user.rawValue, text: "Add Porto."),
    ]
    let next = try #require(
      routeContinuation(messages: turns, fromRoute: "Studio", systemPrompt: nil))
    #expect(next.promptIndex == 2)
    #expect(next.systemPrompt.contains("Person: Plan a trip."))
    #expect(next.systemPrompt.contains("Assistant: Three days."))
  }
}
