import Foundation
import Testing

@testable import WhelkKit

@Suite("Conversation day grouping")
struct ConversationDayGroupingTests {

  private let calendar: Calendar = {
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = TimeZone(identifier: "UTC")!
    return cal
  }()
  private let locale = Locale(identifier: "en_US_POSIX")
  private var now: Date {
    calendar.date(from: DateComponents(year: 2026, month: 7, day: 24, hour: 12))!
  }

  private func day(_ offset: Int) -> Date {
    calendar.date(byAdding: .day, value: offset, to: now)!
  }

  private func record(_ title: String, at date: Date, pinned: Bool = false) -> ConversationRecord {
    ConversationRecord(title: title, updatedAt: date, pinned: pinned)
  }

  private func sections(_ records: [ConversationRecord]) -> [ConversationDayGrouping.Section] {
    ConversationDayGrouping.sections(for: records, now: now, calendar: calendar, locale: locale)
  }

  @Test("section titles follow the injected locale, not the environment")
  func titlesFollowTheInjectedLocale() {
    let records = [record("today", at: now), record("old", at: day(-200))]
    let posix = ConversationDayGrouping.sections(
      for: records, now: now, calendar: calendar, locale: Locale(identifier: "en_US_POSIX")
    )
    let french = ConversationDayGrouping.sections(
      for: records, now: now, calendar: calendar, locale: Locale(identifier: "fr_FR")
    )
    #expect(posix.count == french.count)
    #expect(posix.map(\.records.count) == french.map(\.records.count))
    #expect(posix[0].title == "Today")
    #expect(french[0].title == "Today")
    #expect(posix[1].title != french[1].title)
  }

  @Test("empty input yields no sections")
  func empty() {
    #expect(sections([]).isEmpty)
  }

  @Test("fixed recency windows bucket by day distance")
  func recencyWindows() {
    let s = sections([
      record("now", at: now),
      record("yesterday", at: day(-1)),
      record("three days", at: day(-3)),
      record("fifteen days", at: day(-15)),
    ])
    #expect(s.map(\.title) == ["Today", "Yesterday", "Previous 7 Days", "Previous 30 Days"])
  }

  @Test("older conversations fall into month sections, most recent first")
  func monthSections() {
    let juneThisYear = calendar.date(from: DateComponents(year: 2026, month: 6, day: 4, hour: 12))!
    let juneLastYear = calendar.date(from: DateComponents(year: 2025, month: 6, day: 10, hour: 12))!
    let s = sections([
      record("today", at: now),
      record("june 2025", at: juneLastYear),
      record("june 2026", at: juneThisYear),
    ])
    #expect(s.map(\.title) == ["Today", "June", "June 2025"])
  }

  @Test("pinned conversations sit in a top section regardless of age")
  func pinnedFirst() {
    let s = sections([
      record("recent", at: day(-1)),
      record("old pin", at: day(-100), pinned: true),
    ])
    #expect(s.first?.title == "Pinned")
    #expect(s.first?.records.map(\.title) == ["old pin"])
    #expect(!s.dropFirst().contains { $0.records.contains { $0.title == "old pin" } })
  }

  @Test("records within a section are sorted newest first")
  func withinSectionSort() {
    let s = sections([
      record("older-today", at: calendar.date(byAdding: .hour, value: -5, to: now)!),
      record("newer-today", at: calendar.date(byAdding: .hour, value: -1, to: now)!),
    ])
    #expect(s.count == 1)
    #expect(s[0].title == "Today")
    #expect(s[0].records.map(\.title) == ["newer-today", "older-today"])
  }

  @Test("full ordering: pinned, then windows, then months")
  func fullOrdering() {
    let juneLastYear = calendar.date(from: DateComponents(year: 2025, month: 6, day: 10, hour: 12))!
    let s = sections([
      record("older-month", at: juneLastYear),
      record("prev30", at: day(-15)),
      record("pinned", at: day(-2), pinned: true),
      record("today", at: now),
      record("prev7", at: day(-4)),
      record("yesterday", at: day(-1)),
    ])
    #expect(
      s.map(\.title) == [
        "Pinned", "Today", "Yesterday", "Previous 7 Days", "Previous 30 Days", "June 2025",
      ])
  }

  @Test("bucketing is relative to the injected now, not the real clock")
  func clockIndependence() {
    let reference = calendar.date(
      from: DateComponents(year: 2020, month: 6, day: 15, hour: 0, minute: 5))!
    let sameDayEdge = calendar.date(
      from: DateComponents(year: 2020, month: 6, day: 15, hour: 0, minute: 1))!
    let dayBeforeEdge = calendar.date(
      from: DateComponents(year: 2020, month: 6, day: 14, hour: 23, minute: 59))!
    let s = ConversationDayGrouping.sections(
      for: [record("edge-today", at: sameDayEdge), record("edge-yesterday", at: dayBeforeEdge)],
      now: reference, calendar: calendar, locale: locale
    )
    #expect(s.map(\.title) == ["Today", "Yesterday"])
  }
}
