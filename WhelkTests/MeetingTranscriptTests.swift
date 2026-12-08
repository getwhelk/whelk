import Foundation
import Testing

@testable import Whelk

@Suite("Two-sided meeting transcript")
struct MeetingTranscriptTests {

  private func at(_ seconds: TimeInterval) -> Date { Date(timeIntervalSince1970: seconds) }

  @Test("both sides are labeled, in the order they were said")
  func labelsBothSides() {
    var transcript = MeetingTranscript()
    transcript.append("Shall we start", from: .me, at: at(1))
    transcript.append("Yes, go ahead", from: .others, at: at(2))
    transcript.append("First item is the migration", from: .me, at: at(3))

    #expect(
      transcript.rendered == """
        Me: Shall we start
        Others: Yes, go ahead
        Me: First item is the migration
        """)
  }

  @Test("a run from one side is one line, not one line per segment")
  func joinsConsecutiveSegments() {
    var transcript = MeetingTranscript()
    transcript.append("So the plan is", from: .others, at: at(1))
    transcript.append("we ship on Friday", from: .others, at: at(2))
    transcript.append("Understood", from: .me, at: at(3))

    #expect(
      transcript.rendered == """
        Others: So the plan is we ship on Friday
        Me: Understood
        """)
  }

  @Test("segments are ordered by when they were said, not when they arrived")
  func sortsByTime() {
    var transcript = MeetingTranscript()
    transcript.append("second", from: .others, at: at(20))
    transcript.append("first", from: .me, at: at(10))

    #expect(
      transcript.rendered == """
        Me: first
        Others: second
        """)
  }

  @Test("blank recognition results are dropped")
  func dropsBlanks() {
    var transcript = MeetingTranscript()
    transcript.append("   ", from: .me, at: at(1))
    transcript.append("\n", from: .others, at: at(2))
    transcript.append("real speech", from: .me, at: at(3))

    #expect(transcript.rendered == "Me: real speech")
    #expect(!transcript.isTwoSided)
  }

  @Test("a one-sided capture is still a transcript, and says it is one-sided")
  func reportsOneSided() {
    var transcript = MeetingTranscript()
    transcript.append("hello", from: .me, at: at(1))

    #expect(!transcript.isEmpty)
    #expect(!transcript.isTwoSided)

    transcript.append("hi", from: .others, at: at(2))
    #expect(transcript.isTwoSided)
  }

  @Test("an empty transcript renders as nothing at all")
  func emptyRendersEmpty() {
    let transcript = MeetingTranscript()
    #expect(transcript.isEmpty)
    #expect(transcript.rendered.isEmpty)
  }
}
