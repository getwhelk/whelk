import Testing
import WhelkKit

@testable import Whelk

struct HubSpendTests {
  private func status(
    active: Bool = false,
    spent: UInt64? = nil,
    cap: UInt64? = nil,
    loopSpent: UInt64? = nil
  ) -> WhelkHubAdapter.HubLoopStatus {
    WhelkHubAdapter.HubLoopStatus(
      active: active,
      spentMicros: spent,
      spendCapMicros: cap,
      loopSpentMicros: loopSpent,
      ruleFlags: [],
      hooksRun: []
    )
  }

  private func row(
    _ s: WhelkHubAdapter.HubLoopStatus, title: String = "A conversation"
  ) -> AppEnvironment.HubSpend? {
    AppEnvironment.HubSpend.from(id: ConversationID("c1"), title: title, status: s)
  }

  @Test func aHubThatDidNotReportSpendGetsNoRow() {
    #expect(row(status()) == nil)
  }

  @Test func zeroIsARealTotalAndGetsARow() {
    let spend = row(status(spent: 0))
    #expect(spend?.spent == "0.00")
    #expect(spend?.loop == nil)
  }

  @Test func anArmedLoopCarriesItsCeilingAndItsUse() {
    let spend = row(status(active: true, spent: 3_000_000, cap: 5_000_000, loopSpent: 1_500_000))
    #expect(spend?.spent == "3.00")
    #expect(spend?.loop?.cap == "5.00")
    #expect(spend?.loop?.used == "1.50")
  }

  @Test func aCapOfZeroStillShows() {
    let spend = row(status(active: true, spent: 0, cap: 0))
    #expect(spend?.loop?.cap == "0.00")
    #expect(spend?.loop?.used == "0.00")
  }

  @Test func anActiveLoopWithNoCapOmitsThePair() {
    let spend = row(status(active: true, spent: 2_000_000))
    #expect(spend?.spent == "2.00")
    #expect(spend?.loop == nil)
  }

  @Test func theFigureCarriesNoCurrencySymbol() {
    let spend = row(status(active: true, spent: 12_500_000, cap: 20_000_000, loopSpent: 500))
    #expect(spend?.spent.contains("$") == false)
    #expect(spend?.loop?.cap.contains("$") == false)
    #expect(spend?.loop?.used.contains("$") == false)
  }
}
