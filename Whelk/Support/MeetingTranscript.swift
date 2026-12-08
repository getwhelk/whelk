import Foundation
import WhelkCore

struct MeetingTranscript: Equatable {
  private(set) var segments: [MeetingSegment] = []

  init() {}

  mutating func append(_ text: String, from side: MeetingSide, at: Date) {
    segments.append(
      MeetingSegment(
        side: side,
        text: text,
        atMs: Int64(at.timeIntervalSince1970 * 1000)
      )
    )
  }

  var rendered: String { renderMeeting(segments: segments) }

  var isEmpty: Bool { rendered.isEmpty }

  var isTwoSided: Bool { meetingIsTwoSided(segments: segments) }
}
