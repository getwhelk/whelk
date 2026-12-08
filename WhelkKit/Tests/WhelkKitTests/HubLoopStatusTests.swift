import Foundation
import Testing

@testable import WhelkKit

@Suite("Hub loop status")
struct HubLoopStatusTests {

  private func decode(_ json: String) throws -> WhelkHubAdapter.HubLoopStatus {
    try #require(hubLoopStatus(body: json))
  }

  @Test("the spend fields decode out of the endpoint's full body")
  func wholeBody() throws {
    let status = try decode(
      """
      {"active":true,"remaining":3,"total":5,"stuck_for":0,"tripped_tools":[],
       "last_exit":null,"spent_micros":1250000,"spend_cap_micros":5000000,
       "loop_spent_micros":250000,"rule_flags":["PAID-001: first paid call"],
       "hooks_run":["scan"]}
      """
    )
    #expect(status.active)
    #expect(status.spentMicros == 1_250_000)
    #expect(status.spendCapMicros == 5_000_000)
    #expect(status.loopSpentMicros == 250_000)
    #expect(status.ruleFlags.count == 1)
    #expect(status.hooksRun == ["scan"])
  }

  @Test("a zero cap is not the same as no cap")
  func zeroIsNotAbsent() throws {
    let armed = try decode(#"{"active":true,"spent_micros":0,"spend_cap_micros":0}"#)
    #expect(armed.spendCapMicros == 0)

    let idle = try decode(#"{"active":false,"spent_micros":0,"spend_cap_micros":null}"#)
    #expect(idle.spendCapMicros == nil)
  }

  @Test("a finished loop still reports what the session spent")
  func sessionTotalOutlivesTheLoop() throws {
    let status = try decode(
      #"{"active":false,"spent_micros":900000,"spend_cap_micros":null,"loop_spent_micros":null}"#
    )
    #expect(status.spentMicros == 900_000)
    #expect(status.loopSpentMicros == nil)
    #expect(!status.active)
  }

  @Test("a server that predates the newer fields still decodes")
  func olderHub() throws {
    let status = try decode(#"{"active":false,"remaining":0,"total":0,"spent_micros":42}"#)
    #expect(status.spentMicros == 42)
    #expect(status.ruleFlags.isEmpty)
    #expect(status.hooksRun.isEmpty)
    #expect(status.spendCapMicros == nil)
  }

  @Test("a server that reports no spend at all reads as unknown, not as zero")
  func absentSpendIsUnknown() throws {
    let status = try decode(#"{"active":true,"remaining":2,"total":5}"#)
    #expect(status.spentMicros == nil)
    #expect(status.active)

    let free = try decode(#"{"active":true,"spent_micros":0}"#)
    #expect(free.spentMicros == 0)
  }

  @Test("a wrong-typed spend is refused")
  func wrongTypedSpendIsRefused() {
    #expect(hubLoopStatus(body: #"{"active":true,"spent_micros":"1250000"}"#) == nil)
  }
}
