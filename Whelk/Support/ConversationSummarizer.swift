import Foundation
import WhelkKit

enum ConversationSummarizer {
  // lint-copy: not-user-facing — a model-facing prompt, never shown.
  static let systemPrompt = """
    You are preparing to hand a conversation off to a coding agent. Read the \
    conversation and write a single, concise, actionable task description — an \
    imperative brief telling the agent exactly what to do next, written as the \
    user would instruct it. Output only the task itself, with no preamble, \
    headings, or commentary.
    """

  static func summarize(
    transcriptMarkdown body: String,
    model: String,
    using session: any ChatSession
  ) async -> String? {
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
}
