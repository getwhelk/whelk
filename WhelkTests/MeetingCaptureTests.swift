import Testing

@testable import Whelk

@Suite("Meeting capture")
struct MeetingCaptureTests {

  @Test("notes carry the transcript with them")
  func notesKeepTheTranscript() {
    let seed = MeetingCapture.seed(
      notes: "Decisions: ship on Friday.",
      rawTranscript: "we agreed to ship on friday"
    )
    #expect(seed.contains("Decisions: ship on Friday."))
    #expect(seed.contains("we agreed to ship on friday"))
  }

  @Test("a failed summary keeps the transcript rather than losing the capture")
  func failedSummaryDegrades() {
    let seed = MeetingCapture.seed(notes: nil, rawTranscript: "we agreed to ship on friday")
    #expect(!seed.isEmpty)
    #expect(seed.contains("we agreed to ship on friday"))
    #expect(seed.contains("not summarized"))
  }

  @Test("an empty summary is treated as no summary")
  func emptySummaryDegrades() {
    let seed = MeetingCapture.seed(notes: "", rawTranscript: "something was said")
    #expect(seed.contains("something was said"))
    #expect(seed.contains("not summarized"))
  }

  @Test("an empty capture seeds nothing at all")
  func emptyCaptureSeedsNothing() {
    #expect(MeetingCapture.seed(notes: nil, rawTranscript: "").isEmpty)
    #expect(MeetingCapture.seed(notes: nil, rawTranscript: "   \n ").isEmpty)
  }

  @Test("the prompt asks for decisions and actions, not an essay")
  func promptShape() {
    let prompt = MeetingCapture.systemPrompt
    #expect(prompt.contains("Decisions"))
    #expect(prompt.contains("Actions"))
    #expect(prompt.contains("Open questions"))
    #expect(prompt.contains("Never invent a name"))
    #expect(prompt.contains("observed, not"))
    #expect(prompt.contains("rely on how many people"))
  }
}
