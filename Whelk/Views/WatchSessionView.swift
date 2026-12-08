import SwiftUI
import WhelkKit

struct WatchedLink: Identifiable {
  let link: WatchLink
  var id: String { link.share }
}

enum WatchUpdate: Sendable {
  case events([SessionEvent])
  case waiting(TailWait?)
  case revoked
}

@MainActor
@Observable
final class WatchSessionModel {
  enum Phase: Equatable {
    case finding
    case notFound
    case watching
    case revoked
  }

  private(set) var phase: Phase = .finding
  private(set) var summary: HubSessionSummary?
  private(set) var transcript = TranscriptState()
  private(set) var wait: TailWait?
  private(set) var unreadable = false
  @ObservationIgnored private let fold = RustProjector().makeResumableFold()
  @ObservationIgnored private var nextSeq: Int64 = 0

  func watch(_ link: WatchLink, candidates: [(baseURL: URL, bearer: String?)]) async {
    guard
      let found = await WhelkHubAdapter.resolveWatch(share: link.share, candidates: candidates)
    else {
      phase = .notFound
      return
    }
    summary = found.summary
    phase = .watching
    for await update in Self.updates(adapter: found.adapter, share: link.share) {
      apply(update)
    }
  }

  func apply(_ update: WatchUpdate) {
    switch update {
    case .events(let events):
      absorb(events)
    case .waiting(let wait):
      self.wait = wait
    case .revoked:
      wait = nil
      phase = .revoked
    }
  }

  private func absorb(_ events: [SessionEvent]) {
    guard let fold else {
      unreadable = true
      return
    }
    let encoder = JSONEncoder()
    let now = Int64((Date().timeIntervalSince1970 * 1000).rounded())
    var rows: [FoldRow] = []
    for event in events {
      guard let data = try? encoder.encode(event) else {
        unreadable = true
        return
      }
      nextSeq += 1
      rows.append(
        FoldRow(
          cursor: EventCursor(seq: nextSeq, device: "watch"), timestampMillis: now,
          payload: String(decoding: data, as: UTF8.self)))
    }
    do {
      transcript = try fold.apply(rows)
    } catch {
      unreadable = true
    }
  }

  nonisolated static func updates(adapter: WhelkHubAdapter, share: String) -> AsyncStream<
    WatchUpdate
  > {
    AsyncStream { continuation in
      let follower = ArmedSessionFollower(
        events: { cursor in
          relay(adapter.watchEvents(share: share, since: cursor), to: continuation)
        },
        write: { events, _ in continuation.yield(.events(events)) },
        record: { event in continuation.yield(.events([event])) },
        waiting: { wait in continuation.yield(.waiting(wait)) }
      )
      let task = Task.detached(priority: .utility) {
        await follower.follow(since: WhelkHubAdapter.replayFromStart)
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  nonisolated static func relay(
    _ stream: AsyncThrowingStream<WhelkHubAdapter.Received, Error>,
    to sink: AsyncStream<WatchUpdate>.Continuation
  ) -> AsyncThrowingStream<WhelkHubAdapter.Received, Error> {
    AsyncThrowingStream { continuation in
      let task = Task {
        do {
          for try await received in stream {
            continuation.yield(received)
          }
          continuation.finish()
        } catch {
          if WhelkHubAdapter.shareRevoked(error) {
            sink.yield(.revoked)
          }
          continuation.finish(throwing: error)
        }
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }
}

struct WatchSessionView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  let link: WatchLink

  @State private var model = WatchSessionModel()

  var body: some View {
    NavigationStack {
      content
        .background(WhelkColor.background)
        .navigationTitle(title)
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
          }
        }
    }
    #if os(macOS)
      .frame(minWidth: 560, idealWidth: 720, minHeight: 520, idealHeight: 640)
    #endif
    .task {
      await model.watch(link, candidates: appEnvironment.watchCandidates(for: link))
    }
  }

  private var title: String {
    if let title = link.title, !title.isEmpty { return title }
    if let workspace = model.summary?.workspace,
      let name = workspace.split(separator: "/").last.map(String.init), !name.isEmpty
    {
      return name
    }
    return String(
      localized: "Shared session",
      comment: "Title of the read-only view of a Work session that its owner shared.")
  }

  @ViewBuilder private var content: some View {
    switch model.phase {
    case .finding:
      ProgressView("Finding the session on your servers")
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    case .notFound:
      ContentUnavailableView {
        Label("Couldn't open this link", systemImage: "eye.slash")
      } description: {
        Text("This link is for a Whelk Server you have not added, or its owner stopped sharing it.")
          .foregroundStyle(WhelkColor.foreground)
      }
      .accessibilityIdentifier("watch-not-found")
    case .watching, .revoked:
      transcriptView
    }
  }

  private var transcriptView: some View {
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 16) {
          header
          ForEach(model.transcript.messages) { message in
            MessageView(
              message: message,
              isBusy: model.transcript.isStreaming,
              onCopy: { Clipboard.copy(message.text) },
              showsFooter: false,
              awaitingPermissionCallID: model.transcript.pendingPermission?.toolCallID,
              askedByOwner: true
            )
            .equatable()
          }
          ForEach(model.transcript.councils) { council in
            CouncilColumnsView(council: council, messages: model.transcript.messages)
          }
          footer
          Color.clear.frame(height: 1).id(bottomID)
        }
        .padding()
        .frame(maxWidth: 760, alignment: .leading)
        .frame(maxWidth: .infinity)
      }
      .onChange(of: model.transcript.messages.last?.text) {
        proxy.scrollTo(bottomID, anchor: .bottom)
      }
      .onChange(of: model.transcript.messages.count) {
        proxy.scrollTo(bottomID, anchor: .bottom)
      }
    }
  }

  private let bottomID = "watch-bottom"

  @ViewBuilder private var header: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text("Read-only. You can follow this session, not prompt it.")
        .foregroundStyle(WhelkColor.foreground)
        .accessibilityIdentifier("watch-read-only")
      HStack(spacing: 8) {
        Text("Status").ledgerSectionLabel()
        Text(statusLabel)
          .font(WhelkFont.data(10))
          .textCase(.uppercase)
          .tracking(1.4)
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityIdentifier("watch-status")
      }
    }
    .padding(.bottom, 8)
    .overlay(alignment: .bottom) {
      Rectangle().fill(WhelkColor.hairline).frame(height: 1)
    }
  }

  @ViewBuilder private var footer: some View {
    if let pending = model.transcript.pendingPermission, model.phase == .watching {
      Text("The agent waits for the owner to answer: \(pending.title)")
        .foregroundStyle(WhelkColor.foreground)
        .padding(.leading, 8)
        .overlay(alignment: .leading) {
          Rectangle().fill(WhelkColor.hairlineEmphasis).frame(width: 2)
        }
        .accessibilityIdentifier("watch-pending-permission")
    }
    if let wait = model.wait, model.phase == .watching {
      Text(wait.sentence)
        .foregroundStyle(WhelkColor.foreground)
    }
    if model.unreadable {
      ErrorRow(
        message: String(
          localized:
            "Part of this session could not be read on this device, so the transcript may be incomplete.",
          comment: "Shown in the read-only watch view when the fold refuses an event."))
    }
    if model.phase == .revoked {
      ErrorRow(
        message: String(
          localized: "The owner stopped sharing this session.",
          comment: "Shown in the read-only watch view when the owner revokes the link.")
      )
      .accessibilityIdentifier("watch-revoked")
    } else if let error = model.transcript.turnError {
      ErrorRow(message: error.displayMessage)
    }
  }

  private var statusLabel: String {
    if model.phase == .revoked {
      return String(
        localized: "Not shared",
        comment: "A watched Work session status: the owner stopped sharing it.")
    }
    switch model.transcript.phase {
    case .awaitingApproval:
      return String(
        localized: "Waiting for the owner",
        comment: "A watched Work session status: the agent waits for the owner to approve.")
    case .accepted, .streaming:
      return String(localized: "Working", comment: "A Work session status: a turn is running.")
    case .idle, .failed:
      break
    }
    switch model.summary?.status {
    case "working" where model.transcript.messages.isEmpty:
      return String(localized: "Working", comment: "A Work session status: a turn is running.")
    case "done":
      return String(localized: "Done", comment: "A Work session status: the run concluded.")
    default:
      return String(
        localized: "Idle", comment: "A Work session status: no turn runs and nothing is pending.")
    }
  }
}
