import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Conversation grouping parity")
struct ConversationGroupingParityTests {
  private let now = Date(timeIntervalSince1970: 1_786_968_000)
  private var nowMillis: Int64 { Int64(now.timeIntervalSince1970 * 1000) }

  private var calendar: Calendar {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(secondsFromGMT: 0)!
    return calendar
  }

  private func record(_ id: String, daysAgo: Int) -> ConversationRecord {
    let when = now.addingTimeInterval(TimeInterval(-daysAgo * 86_400))
    return ConversationRecord(
      id: ConversationID(id),
      title: id,
      createdAt: when,
      updatedAt: when,
      pinned: false
    )
  }

  @Test("The same days fall in the same groups")
  func membershipAgrees() {
    let days = [0, 1, 2, 6, 7, 29, 30, 45, 200, 400]
    let records = days.map { record("d\($0)", daysAgo: $0) }

    let sections = ConversationDayGrouping.sections(
      for: records, now: now, calendar: calendar, locale: Locale(identifier: "en_US"))

    var swiftGroup: [String: String] = [:]
    for section in sections {
      for record in section.records { swiftGroup[record.id.rawValue] = section.title }
    }

    var coreGroup: [String: Int64] = [:]
    for (index, day) in days.enumerated() {
      let millis = nowMillis - Int64(day) * 86_400_000
      coreGroup["d\(days[index])"] = dayBucketRank(
        bucket: dayBucket(updatedAtMillis: millis, nowMillis: nowMillis, utcOffsetSeconds: 0))
      _ = millis
    }

    for left in days {
      for right in days {
        let sameOnSwift = swiftGroup["d\(left)"] == swiftGroup["d\(right)"]
        let sameInCore = coreGroup["d\(left)"] == coreGroup["d\(right)"]
        #expect(
          sameOnSwift == sameInCore,
          "day \(left) and day \(right): Swift groups them \(sameOnSwift ? "together" : "apart") and the core groups them \(sameInCore ? "together" : "apart")"
        )
      }
    }
  }

  @Test("The groups are in the same order")
  func orderAgrees() {
    let days = [0, 1, 3, 10, 40, 100, 400]
    let records = days.map { record("d\($0)", daysAgo: $0) }

    let sections = ConversationDayGrouping.sections(
      for: records, now: now, calendar: calendar, locale: Locale(identifier: "en_US"))
    let swiftOrder = sections.compactMap { $0.records.first?.id.rawValue }

    let coreOrder =
      days
      .map { day -> (String, Int64) in
        let millis = nowMillis - Int64(day) * 86_400_000
        return (
          "d\(day)",
          dayBucketRank(
            bucket: dayBucket(
              updatedAtMillis: millis, nowMillis: nowMillis, utcOffsetSeconds: 0))
        )
      }
      .sorted { $0.1 < $1.1 }
      .map(\.0)

    #expect(
      swiftOrder == coreOrder,
      "Swift orders the groups \(swiftOrder) and the core orders them \(coreOrder)"
    )
  }

  @Test("A future conversation is Today on both sides")
  func skewAgrees() {
    let tomorrow = record("tomorrow", daysAgo: -1)
    let sections = ConversationDayGrouping.sections(
      for: [tomorrow, record("today", daysAgo: 0)],
      now: now, calendar: calendar, locale: Locale(identifier: "en_US"))

    #expect(sections.count == 1, "Swift split a skewed row into its own section")
    #expect(
      dayBucket(
        updatedAtMillis: nowMillis + 86_400_000, nowMillis: nowMillis, utcOffsetSeconds: 0)
        == .today
    )
  }
}
