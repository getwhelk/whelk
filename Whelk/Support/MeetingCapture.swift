import Foundation
import WhelkKit

enum MeetingCapture {
  static var systemPrompt: String { meetingSystemPrompt() }

  static func notes(
    from transcript: String,
    model: String,
    using session: any ChatSession
  ) async -> String? {
    let body = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !body.isEmpty else { return nil }

    let request = ChatRequest(
      model: model,
      messages: [ChatMessage(role: .user, content: body)],
      systemPrompt: systemPrompt
    )
    var collected = ""
    for await event in session.stream(request) {
      switch event {
      case .messageDelta(let delta) where delta.channel == .text:
        collected += delta.text
      case .error:
        return nil
      default:
        break
      }
    }
    let trimmed = collected.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  static func seed(notes: String?, rawTranscript: String) -> String {
    meetingSeed(notes: notes, rawTranscript: rawTranscript)
  }
}
