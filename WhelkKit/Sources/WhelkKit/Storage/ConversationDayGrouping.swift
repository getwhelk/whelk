import Foundation

public enum ConversationDayGrouping {
  public struct Section: Equatable, Identifiable, Sendable {
    public var id: String { title }
    public var title: String
    public var records: [ConversationRecord]

    public init(title: String, records: [ConversationRecord]) {
      self.title = title
      self.records = records
    }
  }

  public static func sections(
    for records: [ConversationRecord],
    now: Date,
    calendar: Calendar = .current,
    locale: Locale = .autoupdatingCurrent
  ) -> [Section] {
    let pinned = records.filter(\.pinned).sorted { $0.updatedAt > $1.updatedAt }
    let unpinned = records.filter { !$0.pinned }

    let nowYear = calendar.component(.year, from: now)
    let monthOnly = monthFormatter("MMMM", calendar: calendar, locale: locale)
    let monthYear = monthFormatter("MMMM yyyy", calendar: calendar, locale: locale)
    var buckets: [String: (rank: Int, records: [ConversationRecord])] = [:]
    for record in unpinned {
      let bucket = self.bucket(
        for: record.updatedAt, now: now, nowYear: nowYear,
        calendar: calendar, locale: locale, monthOnly: monthOnly, monthYear: monthYear
      )
      buckets[bucket.title, default: (bucket.rank, [])].records.append(record)
    }

    var sections: [Section] = []
    if !pinned.isEmpty {
      sections.append(
        Section(
          title: String(
            localized: "Pinned",
            bundle: .module,
            locale: locale,
            comment: "Conversation list section holding pinned conversations, above the dated ones."
          ),
          records: pinned
        ))
    }
    for (title, bucket) in buckets.sorted(by: { $0.value.rank < $1.value.rank }) {
      sections.append(
        Section(title: title, records: bucket.records.sorted { $0.updatedAt > $1.updatedAt }))
    }
    return sections
  }

  private static func bucket(
    for date: Date,
    now: Date,
    nowYear: Int,
    calendar: Calendar,
    locale: Locale,
    monthOnly: DateFormatter,
    monthYear: DateFormatter
  ) -> (rank: Int, title: String) {
    let days =
      calendar.dateComponents(
        [.day],
        from: calendar.startOfDay(for: date),
        to: calendar.startOfDay(for: now)
      ).day ?? 0
    if days <= 0 {
      return (
        0,
        String(
          localized: "Today",
          bundle: .module,
          locale: locale,
          comment: "Conversation list section for conversations updated today."
        )
      )
    }
    if days == 1 {
      return (
        1,
        String(
          localized: "Yesterday",
          bundle: .module,
          locale: locale,
          comment: "Conversation list section for conversations updated yesterday."
        )
      )
    }
    if days < 7 {
      return (
        2,
        String(
          localized: "Previous 7 Days",
          bundle: .module,
          locale: locale,
          comment: "Conversation list section for the past week, excluding today and yesterday."
        )
      )
    }
    if days < 30 {
      return (
        3,
        String(
          localized: "Previous 30 Days",
          bundle: .module,
          locale: locale,
          comment: "Conversation list section for the past month, excluding the past week."
        )
      )
    }

    let comps = calendar.dateComponents([.year, .month], from: date)
    let sameYear = comps.year == nowYear
    let rank = 4 + (1_000_000 - ((comps.year ?? 0) * 12 + (comps.month ?? 0)))
    return (rank, (sameYear ? monthOnly : monthYear).string(from: date))
  }

  private static func monthFormatter(_ template: String, calendar: Calendar, locale: Locale)
    -> DateFormatter
  {
    let formatter = DateFormatter()
    formatter.calendar = calendar
    formatter.locale = locale
    formatter.setLocalizedDateFormatFromTemplate(template)
    return formatter
  }
}
