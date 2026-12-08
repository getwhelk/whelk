import SwiftUI
import WhelkKit

struct TraceView: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  let sessionId: String

  private enum Phase {
    case loading
    case ready(RunTrace)
    case noServer
    case unreachable(said: String?)
  }

  @State private var phase: Phase = .loading

  var body: some View {
    content
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      #if os(macOS)
        .frame(minWidth: 520, idealWidth: 600, minHeight: 500)
      #endif
      .navigationTitle("Run trace")
      .inlineNavigationTitle()
      .task { await load() }
  }

  @ViewBuilder private var content: some View {
    switch phase {
    case .loading:
      ProgressView("Reading the trace")
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    case .noServer:
      ContentUnavailableView(
        "No Whelk Server",
        systemImage: "server.rack",
        description: Text(
          "This device holds no Whelk Server, so there is no trace to read. Add one in Settings."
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
              comment: "Shown when the trace could not reach the server and it gave no reason."))
      } actions: {
        Button("Try again") { Task { await load() } }
      }
    case .ready(let trace) where trace.turns.isEmpty:
      ContentUnavailableView {
        Label("No turns yet", systemImage: "list.bullet.rectangle")
      } description: {
        Text("This session has run no turn, so the trace is empty.")
      }
    case .ready(let trace):
      Form {
        ForEach(trace.turns) { turn in
          turnSection(turn)
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
      #endif
    }
  }

  @ViewBuilder private func turnSection(_ turn: TraceTurn) -> some View {
    Section {
      if let model = turn.model, !model.isEmpty {
        labeledData(Text("Model"), value: model)
      }
      if let server = turn.server, !server.isEmpty {
        labeledData(Text("Server"), value: server)
      }
      if let stop = turn.stopReason, !stop.isEmpty {
        LabeledContent {
          Text(stop).foregroundStyle(WhelkColor.foreground)
        } label: {
          Text("Stop reason").foregroundStyle(WhelkColor.secondary)
        }
      }
      if let tokens = turn.tokens {
        labeledData(Text("Tokens"), value: tokensLine(tokens))
      }
      ForEach(turn.toolCalls) { call in
        toolCallRow(call)
      }
      ForEach(Array(turn.errors.enumerated()), id: \.offset) { _, line in
        Label {
          Text(line).foregroundStyle(WhelkColor.danger)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
        }
        .font(WhelkFont.text(.footnote))
      }
      ForEach(Array(turn.reverts.enumerated()), id: \.offset) { _, line in
        Label {
          Text(line).foregroundStyle(WhelkColor.foreground)
        } icon: {
          Image(systemName: "arrow.uturn.backward")
        }
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.secondary)
      }
    } header: {
      Text(turn.messageId).ledgerSectionLabel()
    }
  }

  @ViewBuilder private func toolCallRow(_ call: TraceToolCall) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 8) {
        Text(call.name).ledgerData().foregroundStyle(WhelkColor.foreground)
        if let connector = call.connector, !connector.isEmpty {
          Text(connector).ledgerData().foregroundStyle(WhelkColor.secondary)
        }
        Spacer(minLength: 8)
        if call.approvalRequested {
          Text("asked").font(WhelkFont.ui(12)).foregroundStyle(WhelkColor.secondary)
        }
      }
      HStack(spacing: 12) {
        if let rung = call.rung, !rung.isEmpty {
          Text(rung).ledgerData().foregroundStyle(WhelkColor.secondary)
        }
        if let status = call.status, !status.isEmpty {
          Text(status)
            .font(WhelkFont.ui(12))
            .foregroundStyle(status == "error" ? WhelkColor.danger : WhelkColor.secondary)
        }
        if let duration = call.durationMs {
          Text(durationLine(duration)).ledgerData().foregroundStyle(WhelkColor.secondary)
        }
      }
    }
    .accessibilityIdentifier("trace-tool-\(call.toolCallId)")
  }

  @ViewBuilder private func labeledData(_ label: Text, value: String) -> some View {
    LabeledContent {
      Text(value).ledgerData().foregroundStyle(WhelkColor.foreground)
    } label: {
      label.foregroundStyle(WhelkColor.secondary)
    }
  }

  private func tokensLine(_ tokens: TraceTokens) -> String {
    "\(tokens.promptTokens) + \(tokens.completionTokens) = \(tokens.totalTokens)"
  }

  private func durationLine(_ milliseconds: Int64) -> String {
    "\(milliseconds) ms"
  }

  private func load() async {
    phase = .loading
    guard let server = appEnvironment.whelkServer() else {
      phase = .noServer
      return
    }
    do {
      let trace = try await TraceClient.trace(
        id: sessionId, baseURL: server.url, token: server.token)
      phase = .ready(trace)
    } catch {
      phase = .unreachable(said: (error as? AdapterError)?.userMessage)
    }
  }
}
