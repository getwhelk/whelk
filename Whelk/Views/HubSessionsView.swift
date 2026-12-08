import SwiftUI
import WhelkKit

struct HubSessionsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  let onAttach: (ConversationID) -> Void

  private enum Phase {
    case loading
    case ready([HubSessionGroup])
    case noServer
    case unreachable(said: String?)
  }

  @State private var phase: Phase = .loading
  @State private var attachError: String?
  @State private var shareError: String?

  var body: some View {
    NavigationStack {
      content
        .scrollContentBackground(.hidden)
        .background(WhelkColor.background)
        .navigationTitle("Sessions")
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
          }
        }
        .alert(
          "Couldn't attach",
          isPresented: Binding(get: { attachError != nil }, set: { if !$0 { attachError = nil } })
        ) {
          Button("OK", role: .cancel) {}
        } message: {
          Text(attachError ?? "")
        }
        .alert(
          "Couldn't change sharing",
          isPresented: Binding(get: { shareError != nil }, set: { if !$0 { shareError = nil } })
        ) {
          Button("OK", role: .cancel) {}
        } message: {
          Text(shareError ?? "")
        }
        .task { await load() }
    }
  }

  @ViewBuilder private var content: some View {
    switch phase {
    case .loading:
      ProgressView("Reading the server")
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    case .noServer:
      ContentUnavailableView(
        "No Whelk Server",
        systemImage: "server.rack",
        description: Text(
          "This device holds no Whelk Server, so there are no sessions to list. Add one in Settings, or pair it by scanning the code it shows."
        )
      )
    case .unreachable(let said):
      ContentUnavailableView {
        Label(
          said == nil ? "Couldn't reach your server" : "Your server refused",
          systemImage: "exclamationmark.triangle")
      } description: {
        Text(
          said
            ?? String(
              localized: "Whelk could not reach the Whelk Server you run. Is it still running?",
              comment:
                "Shown when the session list could not reach the server and it gave no reason."))
      } actions: {
        Button("Try again") { Task { await load() } }
      }
    case .ready(let groups) where groups.isEmpty:
      ContentUnavailableView {
        Label {
          Text("No live sessions")
        } icon: {
          TuckFigure(width: 120)
        }
      } description: {
        Text("When a session is running on your server, it appears here to attach to.")
      }
    case .ready(let groups):
      List {
        Section {
          ForEach(groups, id: \.session.sessionId) { group in
            sessionRow(group.session, isChild: false)
            ForEach(group.children, id: \.sessionId) { child in
              sessionRow(child, isChild: true)
            }
          }
        } header: {
          Text("Sessions on your server").ledgerSectionLabel()
        } footer: {
          Text(
            "Attaching replays a session onto this device. Your other devices keep their own record."
          )
        }
      }
    }
  }

  @ViewBuilder private func sessionRow(_ summary: HubSessionSummary, isChild: Bool) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      Button {
        attach(summary)
      } label: {
        HubSessionRow(summary: summary, isChild: isChild)
      }
      .buttonStyle(.plain)
      .accessibilityIdentifier("hub-session-\(summary.sessionId)")
      NavigationLink {
        TraceView(sessionId: summary.sessionId)
      } label: {
        Label("Run trace", systemImage: "list.bullet.rectangle")
          .font(WhelkFont.ui(12))
          .foregroundStyle(WhelkColor.secondary)
      }
      .accessibilityIdentifier("hub-session-trace-\(summary.sessionId)")
    }
    .listRowInsets(
      EdgeInsets(top: 8, leading: isChild ? 32 : 16, bottom: 8, trailing: 16)
    )
    .contextMenu {
      if !isChild { sharingActions(summary) }
    }
    .swipeActions(edge: .trailing) {
      if !isChild { sharingActions(summary) }
    }
  }

  @ViewBuilder private func sharingActions(_ summary: HubSessionSummary) -> some View {
    Button {
      Task { await share(summary) }
    } label: {
      Label("Share read-only link", systemImage: "eye")
    }
    .accessibilityIdentifier("hub-session-share-\(summary.sessionId)")
    if summary.shared {
      Button(role: .destructive) {
        Task { await stopSharing(summary) }
      } label: {
        Label("Stop sharing", systemImage: "eye.slash")
      }
      .accessibilityIdentifier("hub-session-unshare-\(summary.sessionId)")
    }
  }

  private func share(_ summary: HubSessionSummary) async {
    do {
      let link = try await appEnvironment.shareHubSession(summary)
      if !ShareSheet.present([link]) {
        shareError = String(
          localized: "The share sheet could not be opened, so nothing was shared.",
          comment: "Shown when the system share sheet cannot be presented.")
      }
    } catch {
      shareError = sharingFailure(error)
    }
    await reloadQuietly()
  }

  private func stopSharing(_ summary: HubSessionSummary) async {
    do {
      try await appEnvironment.unshareHubSession(summary)
    } catch {
      shareError = sharingFailure(error)
    }
    await reloadQuietly()
  }

  private func sharingFailure(_ error: any Error) -> String {
    (error as? AdapterError)?.userMessage
      ?? String(
        localized:
          "Whelk could not change sharing for this session. Check that your Whelk Server is reachable, then try again.",
        comment: "Shown when sharing or unsharing a Work session fails with no clearer reason.")
  }

  private func reloadQuietly() async {
    guard let groups = try? await appEnvironment.listHubSessionGroups() else { return }
    phase = .ready(groups)
  }

  private func load() async {
    phase = .loading
    guard appEnvironment.hubEndpoint() != nil else {
      phase = .noServer
      return
    }
    do {
      phase = .ready(try await appEnvironment.listHubSessionGroups())
    } catch {
      phase = .unreachable(said: (error as? AdapterError)?.userMessage)
    }
  }

  private func attach(_ summary: HubSessionSummary) {
    do {
      let id = try appEnvironment.attachToHubSession(summary)
      onAttach(id)
    } catch {
      attachError = String(
        localized: "This session could not be attached. Is your server still reachable?",
        comment: "Shown when attaching to a hub session fails.")
    }
  }
}

private struct HubSessionRow: View {
  let summary: HubSessionSummary
  var isChild: Bool = false

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 8) {
        if isChild {
          Text("Subagent")
            .font(WhelkFont.data(10))
            .textCase(.uppercase)
            .tracking(1.4)
            .foregroundStyle(WhelkColor.secondary)
        }
        Text(workspaceName).ledgerData(15)
        if summary.shared {
          Text("Shared")
            .font(WhelkFont.data(10))
            .textCase(.uppercase)
            .tracking(1.4)
            .foregroundStyle(WhelkColor.secondary)
            .accessibilityIdentifier("hub-session-shared-\(summary.sessionId)")
        }
        Spacer(minLength: 8)
        statusChip
      }
      HStack(spacing: 8) {
        Text(
          summary.model.isEmpty
            ? String(
              localized: "no model",
              comment: "Shown in a session row when the session names no model.")
            : summary.model
        )
        .font(WhelkFont.ui(12))
        .foregroundStyle(WhelkColor.secondary)
        Text("\(summary.turns) turns")
          .font(WhelkFont.ui(12))
          .foregroundStyle(WhelkColor.secondary)
      }
    }
    .accessibilityElement(children: .combine)
  }

  @ViewBuilder private var statusChip: some View {
    if summary.status == "waiting_for_you" {
      Text("Waiting for you")
        .font(WhelkFont.data(10))
        .textCase(.uppercase)
        .tracking(1.4)
        .foregroundStyle(WhelkColor.sealText)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(WhelkColor.seal, in: Capsule())
    } else {
      Text(statusLabel)
        .font(WhelkFont.data(10))
        .textCase(.uppercase)
        .tracking(1.4)
        .foregroundStyle(WhelkColor.secondary)
    }
  }

  private var statusLabel: String {
    switch summary.status {
    case "working":
      return String(localized: "Working", comment: "A Work session status: a turn is running.")
    case "done":
      return String(localized: "Done", comment: "A Work session status: the run concluded.")
    default:
      return String(
        localized: "Idle", comment: "A Work session status: no turn runs and nothing is pending.")
    }
  }

  private var workspaceName: String {
    let name = summary.workspace.split(separator: "/").last.map(String.init) ?? ""
    return name.isEmpty ? summary.workspace : name
  }
}
