import SwiftUI
import WhelkKit

struct ParkedApprovalSheet: View {
  let conversationID: ConversationID
  var onDismiss: () -> Void

  @Environment(AppEnvironment.self) private var appEnvironment

  @State private var request: PermissionRequest?
  @State private var title = ""
  @State private var host: String?
  @State private var answering = false
  @State private var gone = false
  @State private var goneBecause: PermissionResolved.Resolution?
  @State private var undelivered: String?

  var body: some View {
    NavigationStack {
      Group {
        if let request {
          card(for: request)
        } else if gone {
          ContentUnavailableView(
            "Nothing to Answer",
            systemImage: "checkmark.circle",
            description: Text(goneSentence)
          )
        } else {
          ProgressView()
        }
      }
      .navigationTitle(title.isEmpty ? Text("Approval") : Text(verbatim: title))
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { onDismiss() }
            .disabled(answering)
        }
      }
    }
    .onAppear(perform: load)
  }

  @ViewBuilder private func card(for request: PermissionRequest) -> some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        Text(request.title)
          .font(WhelkFont.text(.callout).bold())
          .foregroundStyle(WhelkColor.foreground)

        if let badge = request.reversibility?.badgeLabel {
          ReversibilityBadge(label: badge)
        }

        if let anchor = request.anchor {
          ApprovalAnchorCard(anchor: anchor)
        }

        if let detail = request.detail, !detail.isEmpty {
          Text(detail)
            .ledgerData()
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(10)
            .ledgerCard()
        }

        if let undelivered {
          Text(undelivered)
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.danger)
        }

        if let host {
          Label {
            Text(host).ledgerData()
          } icon: {
            Image(systemName: "desktopcomputer")
          }
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityLabel("Runs on \(host)")
        }

        if let scope = request.alwaysScope, !scope.isEmpty {
          Text(
            "Allowing for this session covers \(Text(scope.formatted(.list(type: .and))).monospaced())"
          )
          .font(WhelkFont.text(.caption))
          .foregroundStyle(WhelkColor.foreground)
        }

        let shortcuts = permissionShortcuts(for: request.options)
        let primaryID = request.options.first { $0.kind == .allow }?.id
        ForEach(request.options, id: \.id) { option in
          Button {
            answer(request: request, option: option)
          } label: {
            PermissionOptionLabel(option: option, primary: option.id == primaryID)
          }
          .buttonStyle(.plain)
          .keyboardShortcut(shortcuts[option.id])
          .disabled(answering)
          .accessibilityIdentifier("parked-approval-\(option.id.rawValue)")
        }
      }
      .padding()
    }
    .overlay {
      if answering { ProgressView().controlSize(.large) }
    }
  }

  private func load() {
    let record = try? appEnvironment.conversations.conversation(id: conversationID)
    title = record?.title ?? ""
    host = record?.agentHost.flatMap { URL(string: $0)?.host }
    let live = try? appEnvironment.conversations.liveTurnState(for: conversationID)
    let pending = live?.pendingPermission
    request = pending
    gone = pending == nil
    goneBecause = live?.lastPermissionResolution?.resolution
  }

  /// What the server said happened to the question, in a sentence; the
  /// guess between two states is only for a record that never said.
  private var goneSentence: String {
    switch goneBecause {
    case .answeredElsewhere:
      return String(
        localized: "You answered this on another device.",
        comment: "The parked question was answered from another client.")
    case .turnEnded:
      return String(
        localized: "The turn ended before you answered.",
        comment: "The parked question's turn ended.")
    case .withdrawn:
      return String(
        localized: "The agent withdrew the question.",
        comment: "The parked question was withdrawn by the server.")
    case nil, .unknown:
      return String(
        localized:
          "This session isn't waiting on you any more. It may have been answered elsewhere, or the turn ended.",
        comment: "The parked question is gone and the record did not say why.")
    }
  }

  private func answer(request: PermissionRequest, option: PermissionOption) {
    answering = true
    undelivered = nil
    Task {
      let failure = await appEnvironment.respondToPermission(
        conversationID: conversationID,
        request: request.requestID,
        option: option.id
      )
      answering = false
      guard failure == nil else {
        undelivered = failure?.userMessage
        return
      }
      onDismiss()
    }
  }
}
