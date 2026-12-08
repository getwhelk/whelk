import SwiftUI
import WhelkKit

struct ToolReviewView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @State private var review = ToolReview(tools: [], sources: [])
  @State private var loaded = false
  @State private var failure: String?
  @State private var selection: String?

  var body: some View {
    NavigationSplitView {
      toolList
        .navigationTitle("Tools")
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
          }
        }
    } detail: {
      if let tool = review.tools.first(where: { $0.name == selection }) {
        ToolDetailView(tool: tool, change: change)
      } else {
        ContentUnavailableView(
          "Pick a tool", systemImage: "wrench.and.screwdriver",
          description: Text("Review a tool, edit what it tells the model, and turn it on."))
      }
    }
    #if os(macOS)
      .frame(minWidth: 720, idealWidth: 860, minHeight: 480, idealHeight: 600)
    #else
      .presentationSizing(.page)
    #endif
    .task {
      guard !loaded else { return }
      loaded = true
      await load()
    }
  }

  private var toolList: some View {
    List(selection: $selection) {
      if let failure {
        Section {
          Text(failure)
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("tool-review-error")
        }
      }
      let waiting = review.tools.filter { !$0.enabled }
      let on = review.tools.filter(\.enabled)
      if !waiting.isEmpty {
        Section {
          ForEach(waiting) { toolRow($0) }
        } header: {
          Text("Off").ledgerSectionLabel()
        }
      }
      if !on.isEmpty {
        Section {
          ForEach(on) { toolRow($0) }
        } header: {
          Text("On").ledgerSectionLabel()
        }
      }
      Section {
        ForEach(review.sources) { source in
          VStack(alignment: .leading, spacing: 4) {
            Text(source.title)
              .foregroundStyle(WhelkColor.foreground)
            Text(source.baseUrl)
              .font(WhelkFont.mono(.caption))
              .foregroundStyle(WhelkColor.secondary)
            if source.drafting {
              Text("Your model is drafting the descriptions.")
                .foregroundStyle(WhelkColor.foreground)
            }
          }
        }
      } header: {
        Text("OpenAPI sources").ledgerSectionLabel()
      } footer: {
        Text(
          "A tool on an MCP server that your server already had at the upgrade stays on. A new tool, a tool on a server added later, and each tool from an OpenAPI source start off. Add an OpenAPI source on your server's admin page. Its credential stays on the server."
        )
      }
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    .refreshable { await load() }
    .accessibilityIdentifier("tool-review-list")
  }

  private func toolRow(_ tool: ReviewedTool) -> some View {
    ToolRow(tool: tool)
      .tag(tool.name)
      .listRowBackground(
        ZStack(alignment: .leading) {
          selection == tool.name ? WhelkColor.background : WhelkColor.surface
          if selection == tool.name {
            Rectangle()
              .fill(WhelkColor.accent)
              .frame(width: 2)
          }
        }
      )
  }

  private func server() -> (url: URL, token: String?)? {
    appEnvironment.whelkServer()
  }

  private func load() async {
    guard let server = server() else {
      failure = String(
        localized: "Add your Whelk Server first. Tools are reviewed on the server you run.",
        comment: "Shown in Tools when no Whelk Server is configured.")
      return
    }
    do {
      review = try await WhelkHubAdapter.toolReview(baseURL: server.url, token: server.token)
      failure = nil
    } catch {
      failure =
        (error as? AdapterError)?.userMessage
        ?? String(
          localized: "Whelk could not read the tools. Is your server still reachable?",
          comment: "Shown in Tools when the list could not be read.")
    }
  }

  private func change(_ edit: ToolEdit) async -> String? {
    guard let server = server() else { return nil }
    do {
      let updated: ReviewedTool
      switch edit {
      case .enabled(let name, let on):
        updated = try await WhelkHubAdapter.setTool(
          name, enabled: on, baseURL: server.url, token: server.token)
      case .describe(let name, let text):
        updated = try await WhelkHubAdapter.describeTool(
          name, text: text, baseURL: server.url, token: server.token)
      case .rollback(let name, let version):
        updated = try await WhelkHubAdapter.rollbackTool(
          name, to: version, baseURL: server.url, token: server.token)
      }
      review = review.replacing(updated)
      return nil
    } catch {
      return (error as? AdapterError)?.userMessage
        ?? String(
          localized: "The server did not take that change. Is it still reachable?",
          comment: "Shown in Tools when a change to a tool failed.")
    }
  }
}

enum ToolEdit {
  case enabled(String, Bool)
  case describe(String, String)
  case rollback(String, Int)
}

private struct ToolRow: View {
  let tool: ReviewedTool

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(tool.name)
        .font(WhelkFont.mono(.callout))
        .foregroundStyle(WhelkColor.foreground)
      Text(ToolDetailView.origin(of: tool))
        .font(WhelkFont.text(.caption))
        .foregroundStyle(WhelkColor.secondary)
    }
    .accessibilityIdentifier("tool-row-\(tool.name)")
  }
}

private struct ToolDetailView: View {
  let tool: ReviewedTool
  let change: (ToolEdit) async -> String?
  @State private var draft = ""
  @State private var failure: String?
  @State private var busy = false

  static func origin(of tool: ReviewedTool) -> String {
    let source =
      tool.kind == ReviewedTool.openAPIKind
      ? String(localized: "OpenAPI", comment: "The source kind of a reviewed tool.")
      : String(localized: "MCP server", comment: "The source kind of a reviewed tool.")
    switch tool.reads {
    case true?:
      return String(
        localized: "\(source), reads", comment: "A tool from an API that only reads.")
    case false?:
      return String(
        localized: "\(source), changes data", comment: "A tool from an API that changes data.")
    case nil:
      return source
    }
  }

  var body: some View {
    Form {
      Section {
        Toggle(
          "On for Work sessions",
          isOn: Binding(
            get: { tool.enabled },
            set: { on in run(.enabled(tool.name, on)) })
        )
        .disabled(busy)
        .accessibilityIdentifier("tool-enabled-toggle")
      } footer: {
        Text(
          "Each call still goes through your approval ladder and the decision audit. Turning a tool off removes it from every session at the next turn."
        )
      }
      Section {
        TextEditor(text: $draft)
          .font(WhelkFont.body)
          .frame(minHeight: 120)
          .accessibilityIdentifier("tool-description-editor")
        Button("Save as a new version") { run(.describe(tool.name, draft)) }
          .disabled(
            busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
              || draft == tool.description
          )
          .accessibilityIdentifier("tool-description-save")
      } header: {
        Text("What the model reads").ledgerSectionLabel()
      }
      if let failure {
        Section {
          Text(failure)
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("tool-change-error")
        }
      }
      Section {
        ForEach(tool.versions.reversed()) { version in
          VersionRow(
            version: version, current: version.text == tool.description,
            rollback: { run(.rollback(tool.name, Int(version.version))) })
        }
      } header: {
        Text("Versions").ledgerSectionLabel()
      }
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    .navigationTitle(tool.name)
    .inlineNavigationTitle()
    .onAppear { draft = tool.description }
    .onChange(of: tool.version) { draft = tool.description }
  }

  private func run(_ edit: ToolEdit) {
    busy = true
    Task {
      failure = await change(edit)
      busy = false
    }
  }
}

private struct VersionRow: View {
  @AppStorage(SettingsKeys.diffPalette) private var paletteWire = ""
  let version: ToolVersion
  let current: Bool
  let rollback: () -> Void

  private var heading: String {
    let when = Date(timeIntervalSince1970: TimeInterval(version.at))
      .formatted(date: .abbreviated, time: .shortened)
    switch version.kind {
    case "origin":
      return String(
        localized: "Version \(version.version), from the source, \(when)",
        comment: "A tool description as its source gave it.")
    case "draft":
      return String(
        localized: "Version \(version.version), drafted by your model, \(when)",
        comment: "A tool description that the operator's model drafted.")
    case "rollback":
      return String(
        localized:
          "Version \(version.version), back to version \(version.from ?? 0), \(when)",
        comment: "A tool description restored from an earlier version.")
    default:
      return String(
        localized: "Version \(version.version), edited, \(when)",
        comment: "A tool description that the operator edited.")
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(heading)
        .font(WhelkFont.text(.caption))
        .foregroundStyle(WhelkColor.secondary)
      ForEach(Array(version.diff.enumerated()), id: \.offset) { _, line in
        HStack(alignment: .firstTextBaseline, spacing: 6) {
          Text(marker(line.op))
            .font(WhelkFont.mono(.callout))
            .foregroundStyle(color(line.op))
            .accessibilityHidden(true)
          Text(line.text)
            .foregroundStyle(WhelkColor.foreground)
        }
      }
      if !current {
        Button("Roll back to this version", action: rollback)
          .accessibilityIdentifier("tool-rollback-\(version.version)")
      }
    }
  }

  private func marker(_ op: String) -> String {
    switch op {
    case ToolDiffLine.added: "+"
    case ToolDiffLine.removed: "-"
    default: " "
    }
  }

  private func color(_ op: String) -> Color {
    let palette = diffPaletteFromWire(stored: paletteWire)
    switch op {
    case ToolDiffLine.added: return palette.added
    case ToolDiffLine.removed: return palette.removed
    default: return WhelkColor.secondary
    }
  }
}
