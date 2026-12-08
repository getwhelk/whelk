import Foundation
import WhelkCore
import WhelkKit

extension AppEnvironment {
  // Wire the Siri intents to the app. Each closure runs on the main actor,
  // because the app process runs the intent.
  func startIntents() {
    WhelkIntentCoordinator.shared.ask = { [weak self] prompt in
      self?.open(.newChat(text: prompt))
    }
    WhelkIntentCoordinator.shared.startWork = { [weak self] task in
      // Open a new chat seeded with the task. A person arms it in Whelk; Siri
      // never arms an agent on its own.
      self?.open(.newChat(text: task))
    }
    WhelkIntentCoordinator.shared.openChat = { [weak self] rawID in
      self?.open(.conversation(id: rawID))
    }
    WhelkIntentCoordinator.shared.workStatus = { [weak self] in
      self?.workStatusSnapshot() ?? WhelkWorkStatus(total: 0, waiting: 0)
    }
    WhelkIntentCoordinator.shared.answer = { [weak self] prompt in
      await self?.answerForSiri(prompt: prompt)
    }
  }

  // Run a one-shot question for Siri: open a new chat on the default route,
  // send the prompt, wait for the turn, and read the answer back. It returns
  // nil when no server can answer or the turn fails, so the intent falls back
  // to opening Whelk. It reads only the answer text, never reasoning or tools.
  func answerForSiri(prompt: String) async -> String? {
    let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return nil }
    guard let route = conversationRoute(server: nil, model: nil),
      let record = try? conversations.createConversation(serverID: route.server.id)
    else {
      return nil
    }
    let systemPrompt = UserDefaults.standard.string(forKey: SettingsKeys.defaultSystemPrompt)
    let request = ChatRequest(
      model: route.model,
      messages: [ChatMessage(role: .user, content: trimmed)],
      systemPrompt: (systemPrompt?.isEmpty == false) ? systemPrompt : nil)
    let userMessageID = MessageID.generate()
    do {
      try await runTurn(
        request, in: record.id, server: route.server,
        options: .init(userText: trimmed, userMessageID: userMessageID))
    } catch {
      return nil
    }
    guard let transcript = try? transcript(for: record.id) else { return nil }
    return whelkLatestAssistantText(transcript)
  }

  // The count of armed Work sessions, and how many wait for an answer or an
  // approval. It reads no message and no transcript.
  private func workStatusSnapshot() -> WhelkWorkStatus {
    let armed = ((try? conversations.conversations()) ?? [])
      .filter { $0.mode == .work }
    let waiting = armed.filter { activeAgentState(for: $0.id).needsApproval }.count
    return WhelkWorkStatus(total: armed.count, waiting: waiting)
  }
}
