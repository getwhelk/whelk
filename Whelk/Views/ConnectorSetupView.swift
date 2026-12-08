import SwiftUI
import WhelkKit

struct ConnectorSetupView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var loaded = false
  @State private var list: ConnectorSetupList?
  @State private var memberCatalog: [WhelkHubAdapter.ConnectorInfo] = []
  @State private var mcp: [AdminMcpServer]?
  @State private var current: [String: String] = [:]
  @State private var edits: [String: String] = [:]
  @State private var results: [String: String] = [:]
  @State private var githubToken = ""
  @State private var newName = ""
  @State private var newURL = ""
  @State private var newBearer = ""
  @State private var newSeats = false
  @State private var notice: String?
  @State private var failure: String?
  @State private var loadFailed = false
  @State private var loadError: String?

  private var isOperator: Bool { list != nil }

  var body: some View {
    NavigationStack {
      Form {
        if appEnvironment.whelkServer() == nil {
          Section {
            Text("Add your Whelk Server first. The setup view reads the server you run.")
              .foregroundStyle(WhelkColor.foreground)
            Button("Open Settings") {
              appEnvironment.open(.settings(section: .server))
              dismiss()
            }
            .accessibilityIdentifier("empty-open-settings")
          }
        } else if loaded, let list {
          ForEach(list.connectors) { connectorSection($0, nodePresent: list.nodePresent) }
          mcpSections
          agentsSection
          brainSection
          styleSection
          messages
        } else if loaded, !memberCatalog.isEmpty {
          memberConnectors
        } else if loaded, loadFailed {
          Section {
            ContentUnavailableView {
              Label("Couldn't load connectors", systemImage: "exclamationmark.triangle")
            } description: {
              Text(
                loadError
                  ?? String(
                    localized: "Is your server still reachable?",
                    comment: "Shown under Couldn't load connectors when the server gave no reason.")
              )
            } actions: {
              Button("Retry") { Task { await load() } }
                .accessibilityIdentifier("connector-setup-retry")
            }
          }
        } else if loaded {
          Section {
            Text(
              "This server offers no connectors yet. The operator turns connectors on and off on the server."
            )
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("connector-setup-member")
          }
        } else {
          Section { ProgressView() }
        }
      }
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 480, idealWidth: 560, minHeight: 520)
      #endif
      .navigationTitle("Connector setup")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .task { await load() }
    }
  }

  @ViewBuilder private var messages: some View {
    if let failure {
      Section {
        Label {
          Text(failure)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
        }
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.danger)
        .accessibilityIdentifier("connector-setup-error")
      }
    }
    if let notice {
      Section {
        Text(notice)
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("connector-setup-notice")
      }
    }
  }

  @ViewBuilder private var memberConnectors: some View {
    Section {
      ForEach(memberCatalog) { connector in
        VStack(alignment: .leading, spacing: 2) {
          HStack(spacing: 8) {
            Text(connector.displayName)
            Spacer(minLength: 8)
            Text(
              connector.enabled
                ? String(localized: "On", comment: "A connector the server has enabled.")
                : String(localized: "Off", comment: "A connector the server has not enabled.")
            )
            .font(WhelkFont.text(.caption))
            .foregroundStyle(WhelkColor.secondary)
          }
          if connector.badged {
            Label("Leaves your network", systemImage: "cloud")
              .font(WhelkFont.text(.caption))
              .foregroundStyle(WhelkColor.caution)
          }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("member-connector-\(connector.id)")
      }
    } header: {
      Text("Connectors").ledgerSectionLabel()
    } footer: {
      VStack(alignment: .leading, spacing: 4) {
        Text(
          "These are the connectors this server has. The operator turns them on and off on the server. Turn an enabled one on for a conversation from its Connectors panel."
        )
        if let notice = appEnvironment.connectorNotice {
          ManagedPolicyNotice(notice)
        }
      }
    }
  }

  @ViewBuilder private var agentsSection: some View {
    Section {
      NavigationLink {
        AgentListView()
      } label: {
        Text("Manage agents")
      }
      .accessibilityIdentifier("connector-agents-manage")
    } header: {
      Text("Agents").ledgerSectionLabel()
    } footer: {
      Text("Each agent keeps its own instructions, memory and habits on this server.")
    }
  }

  @ViewBuilder private var brainSection: some View {
    Section {
      NavigationLink {
        BrainMemoryView()
      } label: {
        Text("View org brain")
      }
      .accessibilityIdentifier("connector-brain-manage")
    } header: {
      Text("Org brain").ledgerSectionLabel()
    } footer: {
      Text("The org brain lives on this server and everyone on it shares its memories.")
    }
  }

  @ViewBuilder private var styleSection: some View {
    Section {
      NavigationLink {
        WritingStyleView()
      } label: {
        Text("View writing style")
      }
      .accessibilityIdentifier("connector-style-manage")
    } header: {
      Text("Writing style").ledgerSectionLabel()
    } footer: {
      Text(
        "Whelk Server builds a writing-style profile from your sent mail and gives it to an agent when it drafts a message. A draft still needs your approval before it sends."
      )
    }
  }

  @ViewBuilder private func connectorSection(_ connector: ConnectorSetup, nodePresent: Bool)
    -> some View
  {
    Section {
      Text(stateLine(connector)).foregroundStyle(WhelkColor.foreground)
      if connector.badged {
        Text("This connector reaches a third party.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      }
      if connector.needsNode && !nodePresent {
        Text("Node must be installed on the machine that runs Whelk Server.")
          .foregroundStyle(WhelkColor.danger)
          .accessibilityIdentifier("connector-needs-node")
      }
      ForEach(Array(connector.guide.enumerated()), id: \.offset) { index, step in
        Text(verbatim: "\(index + 1). \(step)")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      }
      ForEach(connector.fields) { fieldRow($0) }
      flowControls(connector)
      if connector.id == "memory" && connector.state == .ready {
        NavigationLink {
          MemoryView()
        } label: {
          Text("View memories")
        }
        .accessibilityIdentifier("connector-memory-manage")
      }
      if let result = results[connector.id] {
        Text(result)
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("connector-result-\(connector.id)")
      }
    } header: {
      Text(connector.displayName).ledgerSectionLabel()
    }
  }

  @ViewBuilder private func fieldRow(_ field: SetupField) -> some View {
    let binding = Binding(
      get: { edits[field.setting] ?? (field.secret ? "" : current[field.setting] ?? "") },
      set: { edits[field.setting] = $0 })
    if !field.choices.isEmpty {
      Picker(
        field.label,
        selection: Binding(
          get: {
            let value = binding.wrappedValue
            return field.choices.contains(value) ? value : (field.choices.first ?? "")
          },
          set: { binding.wrappedValue = $0 })
      ) {
        ForEach(field.choices, id: \.self) { Text(verbatim: $0).tag($0) }
      }
      .accessibilityIdentifier("connector-field-\(field.setting)")
    } else if field.secret {
      SecureField(
        field.label, text: binding,
        prompt: field.isSet ? Text("(set)") : Text(verbatim: field.placeholder)
      )
      .foregroundStyle(WhelkColor.foreground)
      .accessibilityIdentifier("connector-field-\(field.setting)")
    } else {
      TextField(field.label, text: binding, prompt: Text(verbatim: field.placeholder))
        .foregroundStyle(WhelkColor.foreground)
        .autocorrectionDisabled()
        .accessibilityIdentifier("connector-field-\(field.setting)")
    }
  }

  @ViewBuilder private func flowControls(_ connector: ConnectorSetup) -> some View {
    if connector.flow == .githubToken {
      SecureField("GitHub token", text: $githubToken)
        .foregroundStyle(WhelkColor.foreground)
        .accessibilityIdentifier("connector-github-token")
      Button("Connect GitHub") { Task { await connectGitHub(connector) } }
        .disabled(githubToken.trimmingCharacters(in: .whitespaces).isEmpty)
        .accessibilityIdentifier("connector-github-connect")
    }
    if connector.flow == .browser {
      Button("Detect") { Task { await detect(connector) } }
        .accessibilityIdentifier("connector-browser-detect")
    }
    HStack(spacing: 16) {
      if !connector.fields.isEmpty {
        Button("Save") { Task { await save(connector) } }
          .accessibilityIdentifier("connector-save-\(connector.id)")
      }
      if connector.checkable {
        Button("Check") { Task { await check(connector) } }
          .accessibilityIdentifier("connector-check-\(connector.id)")
      }
    }
    .buttonStyle(.borderless)
  }

  @ViewBuilder private var mcpSections: some View {
    Section {
      if let mcp {
        if mcp.isEmpty {
          Text("No MCP server is added.").foregroundStyle(WhelkColor.foreground)
        }
        ForEach(mcp) { mcpRow($0) }
      }
    } header: {
      Text("MCP servers").ledgerSectionLabel()
    } footer: {
      Text("Restart the server to apply a change.")
    }
    if mcp != nil {
      Section {
        TextField("Name", text: $newName)
          .foregroundStyle(WhelkColor.foreground)
          .autocorrectionDisabled()
          .accessibilityIdentifier("mcp-add-name")
        TextField("URL", text: $newURL)
          .foregroundStyle(WhelkColor.foreground)
          .autocorrectionDisabled()
          .accessibilityIdentifier("mcp-add-url")
        SecureField("Bearer token (optional)", text: $newBearer)
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("mcp-add-bearer")
        Toggle("Seats", isOn: $newSeats)
          .accessibilityIdentifier("mcp-add-seats")
        Button("Add") { Task { await addMcp() } }
          .disabled(
            newName.trimmingCharacters(in: .whitespaces).isEmpty
              || newURL.trimmingCharacters(in: .whitespaces).isEmpty
          )
          .accessibilityIdentifier("mcp-add-button")
      }
    }
  }

  @ViewBuilder private func mcpRow(_ server: AdminMcpServer) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack {
        Text(verbatim: server.id).ledgerData().foregroundStyle(WhelkColor.foreground)
        Spacer()
        if server.seats { Text("Seats").ledgerData() }
      }
      Text(verbatim: server.url).ledgerData()
      if let problem = server.problem {
        Text(verbatim: problem)
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.danger)
      }
      Button("Remove", role: .destructive) { Task { await removeMcp(server) } }
        .buttonStyle(.borderless)
        .accessibilityIdentifier("mcp-remove-\(server.id)")
    }
  }

  private func stateLine(_ connector: ConnectorSetup) -> String {
    let label: String
    switch connector.state {
    case .ready: label = String(localized: "Ready.", comment: "A connector is ready to use.")
    case .needsSetup:
      label = String(localized: "Needs setup.", comment: "A connector has missing settings.")
    case .needsAuth:
      label = String(localized: "Needs sign in.", comment: "A connector needs a person to sign in.")
    case .broken:
      label = String(localized: "Not available.", comment: "A connector cannot run on this server.")
    }
    guard let reason = connector.reason else { return label }
    return "\(label) \(reason)"
  }

  private func load() async {
    guard let server = appEnvironment.whelkServer() else { return }
    loadFailed = false
    loadError = nil
    do {
      list = try await ConnectorSetupClient.operatorList(baseURL: server.url, token: server.token)
      if list != nil {
        current =
          (try? await ConnectorSetupClient.currentValues(baseURL: server.url, token: server.token))
          ?? [:]
        mcp = try await ConnectorSetupClient.mcpServers(baseURL: server.url, token: server.token)
      } else {
        memberCatalog = try await WhelkHubAdapter.catalog(
          baseURL: server.url, token: server.token
        ).filter { appEnvironment.allowsConnector($0.id) }
      }
    } catch let error as AdapterError {
      failure = error.userMessage
      loadFailed = true
      loadError = error.userMessage
    } catch {
      failure = Self.unfinished
      loadFailed = true
    }
    loaded = true
  }

  private func values(of connector: ConnectorSetup) -> [String: String] {
    var shown: [String: String] = [:]
    for field in connector.fields {
      shown[field.setting] =
        edits[field.setting] ?? (field.secret ? "" : current[field.setting] ?? "")
    }
    return shown
  }

  private func perform(_ work: (_ server: (url: URL, token: String?)) async throws -> Void) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    notice = nil
    do {
      try await work(server)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func save(_ connector: ConnectorSetup) async {
    await perform { server in
      let changes = ConnectorSetupClient.changes(for: connector, edited: values(of: connector))
      try await ConnectorSetupClient.save(changes, baseURL: server.url, token: server.token)
      for field in connector.fields where field.secret { edits[field.setting] = nil }
      notice = Self.restartNotice
    }
  }

  private func check(_ connector: ConnectorSetup) async {
    await perform { server in
      let result = try await ConnectorSetupClient.check(
        id: connector.id, fields: values(of: connector), baseURL: server.url, token: server.token)
      results[connector.id] = result.detail
    }
  }

  private func connectGitHub(_ connector: ConnectorSetup) async {
    await perform { server in
      try await ConnectorSetupClient.connectGitHub(
        githubToken: githubToken.trimmingCharacters(in: .whitespaces), baseURL: server.url,
        token: server.token)
      githubToken = ""
      results[connector.id] = String(
        localized: "GitHub is connected.", comment: "Shown after the GitHub token is accepted.")
    }
  }

  private func detect(_ connector: ConnectorSetup) async {
    await perform { server in
      let report = try await ConnectorSetupClient.detectBrowser(
        baseURL: server.url, token: server.token)
      if let browser = report.browser, let field = connector.fields.first(where: { !$0.secret }) {
        edits[field.setting] = browser
      }
      results[connector.id] = Self.detectLine(report)
    }
  }

  private func addMcp() async {
    await perform { server in
      try await ConnectorSetupClient.addMcpServer(
        id: newName.trimmingCharacters(in: .whitespaces),
        url: newURL.trimmingCharacters(in: .whitespaces), bearer: newBearer, seats: newSeats,
        baseURL: server.url, token: server.token)
      newName = ""
      newURL = ""
      newBearer = ""
      newSeats = false
      mcp = try await ConnectorSetupClient.mcpServers(baseURL: server.url, token: server.token)
      notice = Self.restartNotice
    }
  }

  private func removeMcp(_ server: AdminMcpServer) async {
    await perform { host in
      try await ConnectorSetupClient.removeMcpServer(
        id: server.id, baseURL: host.url, token: host.token)
      mcp = try await ConnectorSetupClient.mcpServers(baseURL: host.url, token: host.token)
      notice = Self.restartNotice
    }
  }

  private static func detectLine(_ report: BrowserReport) -> String {
    let found = String(localized: "Found", comment: "A tool was found on the server.")
    let missing = String(localized: "Not found", comment: "A tool was not found on the server.")
    let browser =
      report.browser
      ?? String(
        localized: "No browser was found.", comment: "Shown when detection finds no browser.")
    // lint-copy: not-user-facing
    let node = "Node: \(report.node ? found : missing)"
    // lint-copy: not-user-facing
    let driver = "safaridriver: \(report.safaridriver ? found : missing)"
    return "\(browser)\n\(node)\n\(driver)"
  }

  private static var restartNotice: String {
    String(
      localized: "Saved. Restart the server to apply it.",
      comment: "Shown after a connector or MCP setting is written. The server reads it at start.")
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for a model management call.")
  }
}
