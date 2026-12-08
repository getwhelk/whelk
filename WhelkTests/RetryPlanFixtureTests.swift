import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("Retry plan wire fixture")
struct RetryPlanFixtureTests {
  private struct Case: Decodable {
    let roles: [String]
    let keep: UInt32?
    let supersedes: UInt32?
  }

  private func cases() throws -> [Case] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/retry-plans.jsonl")
    return try String(contentsOf: url, encoding: .utf8)
      .split(separator: "\n")
      .map { try JSONDecoder().decode(Case.self, from: Data($0.utf8)) }
  }

  @Test("a retry request always ends on a user turn")
  func everyPlanEndsOnAUserTurn() throws {
    let all = try cases()
    #expect(all.count == 5, "the shared retry-plan fixture changed; update all three suites")
    for item in all {
      let plan = retryPlan(roles: item.roles)
      #expect(plan?.keep == item.keep, "\(item.roles)")
      #expect(plan?.supersedes == item.supersedes, "\(item.roles)")
      if let plan {
        #expect(item.roles[Int(plan.keep) - 1] == "user")
      }
    }
  }
}
