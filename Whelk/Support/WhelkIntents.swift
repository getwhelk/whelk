import AppIntents
import Foundation
import WhelkKit

// WHK-1881. App Intents let Siri AI reach Whelk: ask a question, open a chat,
// start a Work session, and report Work status. An intent returns only a short
// status to Siri, never the content of an answer. The answer shows in Whelk.
// An approval of an agent action is never an intent: Siri cannot approve an
// action, so a person always confirms it in Whelk.

// The app process runs each intent, so an intent reaches the app through this
// coordinator. The app sets the closures at launch; before that a call does
// nothing rather than reach for state that is not ready.

@MainActor
final class WhelkIntentCoordinator {
  static let shared = WhelkIntentCoordinator()

  var ask: (String) -> Void = { _ in }
  var startWork: (String) -> Void = { _ in }
  var openChat: (String) -> Void = { _ in }
  var workStatus: () -> WhelkWorkStatus = { WhelkWorkStatus(total: 0, waiting: 0) }
  // Runs the prompt and returns the answer, for the full-answer-in-Siri
  // setting (WHK-1886). Nil when the app cannot answer.
  var answer: @MainActor (String) async -> String? = { _ in nil }

  private init() {}
}

struct WhelkWorkStatus: Sendable, Equatable {
  let total: Int
  let waiting: Int
}

// The text of the newest assistant message in a transcript, with its segments
// joined and trimmed. Nil when there is no assistant text yet. It reads no
// reasoning and no tool output, only the answer.
func whelkLatestAssistantText(_ transcript: TranscriptState) -> String? {
  guard let message = transcript.messages.last(where: { $0.role == .assistant }) else {
    return nil
  }
  let text =
    message.segments
    .compactMap { segment -> String? in
      if case .text(let value) = segment { return value }
      return nil
    }
    .joined()
    .trimmingCharacters(in: .whitespacesAndNewlines)
  return text.isEmpty ? nil : text
}

// The spoken status for a count of Work sessions. It names how many run and how
// many wait for the person, and never names a session or its content.
func whelkWorkStatusLine(_ status: WhelkWorkStatus) -> String {
  if status.total == 0 {
    return String(
      localized: "No Work sessions are running.",
      comment: "Siri status when no Work session runs.")
  }
  if status.waiting == 0 {
    return String(
      localized: "Work sessions running: \(status.total). None wait for you.",
      comment: "Siri status: how many Work sessions run, none waiting.")
  }
  return String(
    localized: "Work sessions running: \(status.total). Waiting for you: \(status.waiting).",
    comment: "Siri status: how many Work sessions run and how many wait for the person.")
}

struct AskWhelkIntent: AppIntent {
  static let title: LocalizedStringResource = "Ask Whelk"
  static let description = IntentDescription(
    LocalizedStringResource(
      "Open Whelk with your question. The answer shows in Whelk.",
      comment: "Siri description of the ask-Whelk intent."))
  static let openAppWhenRun = true

  @Parameter(title: "Question")
  var prompt: String

  @MainActor
  func perform() async throws -> some IntentResult & ProvidesDialog {
    // When the person allows full answers in Siri, run the prompt and read the
    // answer back. Siri can process that text on Apple's servers, so the
    // setting is off by default (WHK-1886). Otherwise, and when no answer comes
    // back, open Whelk with the question so the answer shows there.
    if UserDefaults.standard.bool(forKey: SettingsKeys.siriFullAnswers) {
      if let answer = await WhelkIntentCoordinator.shared.answer(prompt), !answer.isEmpty {
        return .result(dialog: IntentDialog(stringLiteral: String(answer.prefix(1200))))
      }
    }
    WhelkIntentCoordinator.shared.ask(prompt)
    return .result(
      dialog: IntentDialog(
        LocalizedStringResource(
          "Whelk is ready with your question.",
          comment: "Siri confirmation after Whelk opens with the person's question.")))
  }
}

struct StartWhelkWorkIntent: AppIntent {
  static let title: LocalizedStringResource = "Start a Whelk Work session"
  static let description = IntentDescription(
    LocalizedStringResource(
      "Open Whelk to start a Work session with a task. You confirm it in Whelk.",
      comment: "Siri description of the start-Work intent."))
  static let openAppWhenRun = true

  @Parameter(title: "Task")
  var task: String

  @MainActor
  func perform() async throws -> some IntentResult & ProvidesDialog {
    WhelkIntentCoordinator.shared.startWork(task)
    return .result(
      dialog: IntentDialog(
        LocalizedStringResource(
          "Whelk is ready to start the Work session.",
          comment: "Siri confirmation after Whelk opens to start a Work session.")))
  }
}

struct OpenWhelkChatIntent: AppIntent {
  static let title: LocalizedStringResource = "Open a Whelk chat"
  static let openAppWhenRun = true

  @Parameter(title: "Chat")
  var target: WhelkChatEntity

  @MainActor
  func perform() async throws -> some IntentResult {
    WhelkIntentCoordinator.shared.openChat(target.id)
    return .result()
  }
}

struct WhelkWorkStatusIntent: AppIntent {
  static let title: LocalizedStringResource = "Check Whelk Work status"
  static let description = IntentDescription(
    LocalizedStringResource(
      "Say how many Work sessions run and how many wait for you.",
      comment: "Siri description of the Work-status intent."))

  @MainActor
  func perform() async throws -> some IntentResult & ProvidesDialog {
    let status = WhelkIntentCoordinator.shared.workStatus()
    return .result(dialog: IntentDialog(stringLiteral: whelkWorkStatusLine(status)))
  }
}

// WHK-1884. The Work flow in one step: a person picks a board card (the ticket
// from WHK-1888) and Whelk opens its Work session. The existing Work Alerts
// then tell the person when that session waits for an answer or an approval, so
// the flow needs no new notification path. Siri AI composes this with the
// WHK-1881 intents.
struct StartWorkFromCardIntent: AppIntent {
  static let title: LocalizedStringResource = "Open a Whelk card's Work session"
  static let description = IntentDescription(
    LocalizedStringResource(
      "Open the Work session of a board card. Whelk alerts you when it needs you.",
      comment: "Siri description of the open-card-Work-session intent."))
  static let openAppWhenRun = true

  @Parameter(title: "Card")
  var card: WhelkCardEntity

  @MainActor
  func perform() async throws -> some IntentResult & ProvidesDialog {
    WhelkIntentCoordinator.shared.openChat(card.conversationId)
    return .result(
      dialog: IntentDialog(
        LocalizedStringResource(
          "Whelk opened the card's Work session.",
          comment: "Siri confirmation after Whelk opens a card's Work session.")))
  }
}

// Spoken phrases for the voice intents, so a person reaches Whelk from Siri
// and the Shortcuts app (WHK-1887). Each phrase names the app with
// \(.applicationName). The App Intents toolchain localizes the phrases and the
// short titles through the AppShortcuts table.
struct WhelkShortcuts: AppShortcutsProvider {
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: AskWhelkIntent(),
      phrases: [
        "Ask \(.applicationName)",
        "Ask \(.applicationName) a question",
      ],
      shortTitle: "Ask Whelk",
      systemImageName: "bubble.left.and.text.bubble.right")
    AppShortcut(
      intent: StartWhelkWorkIntent(),
      phrases: [
        "Start a \(.applicationName) Work session",
        "Start Work in \(.applicationName)",
      ],
      shortTitle: "Start Work",
      systemImageName: "play.circle")
    AppShortcut(
      intent: WhelkWorkStatusIntent(),
      phrases: [
        "Check \(.applicationName) Work status",
        "What is \(.applicationName) working on",
      ],
      shortTitle: "Work status",
      systemImageName: "list.bullet.rectangle")
  }
}
