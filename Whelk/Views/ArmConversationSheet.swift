import SwiftUI
import WhelkKit

struct ArmConversationSheet: View {
  enum Mode: Equatable, Identifiable {
    case create
    case existing(ConversationID)

    var id: String {
      switch self {
      case .create: "create"
      case .existing(let id): "existing-\(id.rawValue)"
      }
    }

    var isExisting: Bool {
      if case .existing = self { return true }
      return false
    }
  }

  static let entryPointLabel = String(
    localized: "Add a workspace",
    comment: "The VoiceOver label of the button that adds a workspace to a conversation.")

  let mode: Mode
  var onArmed: (ConversationID) -> Void

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var agentServers: [ServerConfig] = []
  @State private var agentModel: String = ""
  @State private var showModelOverride = false
  @State private var workspaceDraft = ""
  @State private var selectedServerID: ServerID?
  @State private var seed = ""
  @State private var isLoadingSeed = false
  @State private var isArming = false
  @State private var armError: String?
  @State private var exposure: String = ""
  @State private var mcpServers: [WhelkHubAdapter.NamedMcpServer] = []
  @State private var pickedMcpServers: Set<String> = []
  @State private var mcpServersUnread: String?
  @State private var knownWorkspaces: [WhelkHubAdapter.KnownWorkspace] = []
  @State private var workspacesUnread: String?
  @State private var cloneRemote = ""
  @State private var cloneBase = ""
  @State private var cloneBranch = ""
  @State private var rung = SetupState.Approvals.saved().startingRung

  private var gitSource: HubGitSource? {
    let raw = cloneRemote.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !raw.isEmpty else { return nil }
    let remote: String
    if raw.contains("://") || raw.contains("@") {
      remote = raw
    } else if raw.split(separator: "/").count == 2 {
      remote = "https://github.com/\(raw).git"
    } else {
      remote = raw
    }
    let base = cloneBase.trimmingCharacters(in: .whitespacesAndNewlines)
    let branch = cloneBranch.trimmingCharacters(in: .whitespacesAndNewlines)
    return HubGitSource(
      remote: remote,
      base: base.isEmpty ? "main" : base,
      branch: branch.isEmpty ? "whelk/work" : branch)
  }

  private var selectedServer: ServerConfig? {
    agentServers.first { $0.id == selectedServerID } ?? agentServers.first
  }

  private var selectedHost: URL? { selectedServer?.baseURL }

  private var chosenRung: ApprovalRung? { harness == .whelkHub ? rung : nil }

  static func title(of rung: ApprovalRung) -> LocalizedStringKey {
    switch rung {
    case .everyAction: "Every action"
    case .writes: "Every change"
    case .leavesWorkspace: "Leaving the workspace"
    case .networkOnly: "Reaching the network"
    }
  }

  static func meaning(of rung: ApprovalRung) -> LocalizedStringKey {
    switch rung {
    case .everyAction: "Every tool call asks first, reads included."
    case .writes: "Reads run. Each edit, command and network call asks first."
    case .leavesWorkspace:
      "Reads, edits, builds and tests in the workspace run. A command, a path outside it, or the network asks first."
    case .networkOnly:
      "Everything on this server runs. Only a call that reaches the network asks first."
    }
  }

  private var harness: AgentHarness? { selectedServer.flatMap { AgentHarness(kind: $0.kind) } }

  private var chosenEndpoint: String? { nil }

  private var chosenModel: String? {
    guard harness == .whelkHub || harness == .acpDsh else { return nil }
    let override = agentModel.trimmingCharacters(in: .whitespaces)
    if !override.isEmpty { return override }
    let server = selectedServer
    if let pinned = server?.defaultModel?.trimmingCharacters(in: .whitespaces), !pinned.isEmpty {
      return pinned
    }
    if let cached = server?.cachedModels.first?.id, !cached.isEmpty {
      return cached
    }
    return serverRouteModel(task: .code)
  }

  private var modelsForSelectedServer: [String] {
    selectedServer?.cachedModels.map(\.id) ?? []
  }

  private var piHostReady: Bool {
    guard let server = selectedServer, server.kind == .pi,
      let connection = PiConnection(urlString: server.baseURL.absoluteString)
    else { return false }
    return (try? PiHostSecret().privateKeyPEM(for: connection))?.isEmpty == false
  }

  var body: some View {
    NavigationStack {
      Form {
        if agentServers.isEmpty {
          Section {
            Text("Add a Whelk Server to give this chat a workspace.")
              .foregroundStyle(WhelkColor.foreground)
            Button("Open Settings") {
              appEnvironment.open(.settings(section: .server))
              dismiss()
            }
            .accessibilityIdentifier("arm-open-settings")
          }
        } else if !canArm {
          Section {
            Text(missingHostMessage)
              .foregroundStyle(WhelkColor.foreground)
          }
        }

        if !agentServers.isEmpty {
          Section {
            if agentServers.count > 1 {
              Picker("Server", selection: serverBinding) {
                ForEach(agentServers) { server in
                  Text("\(server.name) (\(server.kind.displayName))")
                    .tag(server.id.rawValue)
                }
              }
              .accessibilityIdentifier("arm-server-picker")
            } else if let server = agentServers.first {
              LabeledContent("Server") {
                Text("\(server.name) (\(server.kind.displayName))")
              }
              .accessibilityIdentifier("arm-server-picker")
            }
            if let host = selectedHost {
              LabeledContent("Host") {
                Text(hostLabel(host))
                  .ledgerData()
                  .textSelection(.enabled)
              }
            }
            if harness == .whelkHub || harness == .acpDsh {
              ForEach(knownWorkspaces) { workspace in
                Button {
                  workspaceDraft = workspace.path
                  saveWorkspace(workspace.path)
                } label: {
                  HStack {
                    VStack(alignment: .leading, spacing: 2) {
                      Text(workspace.path)
                        .font(WhelkFont.data(14))
                        .foregroundStyle(WhelkColor.foreground)
                      Text(Self.workspaceSource(workspace.source))
                        .font(WhelkFont.text(.footnote))
                        .foregroundStyle(WhelkColor.foreground)
                    }
                    Spacer()
                    if workspaceDraft == workspace.path {
                      Image(systemName: "checkmark").foregroundStyle(WhelkColor.accent)
                        .accessibilityHidden(true)
                    }
                  }
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(workspaceDraft == workspace.path ? .isSelected : [])
                .accessibilityIdentifier("arm-workspace-choice-\(workspace.path)")
              }
              LabeledContent("Workspace") {
                HStack(spacing: 8) {
                  TextField("/absolute/path on the server", text: $workspaceDraft)
                    .font(WhelkFont.data(14))
                    .noAutocapitalization()
                    .autocorrectionDisabled()
                    .multilineTextAlignment(.trailing)
                    .accessibilityIdentifier("arm-workspace-field")
                    .onSubmit { saveTypedWorkspace() }
                  Button("Set") { saveTypedWorkspace() }
                    .disabled(
                      workspaceDraft.trimmingCharacters(in: .whitespaces).isEmpty
                        || workspaceDraft == (selectedServer?.workspace ?? "")
                    )
                }
              }
              if let workspacesUnread {
                Text(workspacesUnread)
                  .font(WhelkFont.text(.footnote))
                  .foregroundStyle(WhelkColor.foreground)
              }
              LabeledContent("Clone a repo") {
                TextField("owner/repo or a git URL", text: $cloneRemote)
                  .font(WhelkFont.data(14))
                  .noAutocapitalization()
                  .autocorrectionDisabled()
                  .multilineTextAlignment(.trailing)
                  .accessibilityIdentifier("arm-clone-remote-field")
              }
              if !cloneRemote.trimmingCharacters(in: .whitespaces).isEmpty {
                LabeledContent("Base branch") {
                  TextField("main", text: $cloneBase)
                    .font(WhelkFont.data(14))
                    .noAutocapitalization()
                    .autocorrectionDisabled()
                    .multilineTextAlignment(.trailing)
                    .accessibilityIdentifier("arm-clone-base-field")
                }
                LabeledContent("New branch") {
                  TextField("whelk/work", text: $cloneBranch)
                    .font(WhelkFont.data(14))
                    .noAutocapitalization()
                    .autocorrectionDisabled()
                    .multilineTextAlignment(.trailing)
                    .accessibilityIdentifier("arm-clone-branch-field")
                }
              }
            } else if let workspace = selectedServer?.workspace, !workspace.isEmpty {
              LabeledContent("Workspace") {
                Text(workspace)
                  .ledgerData()
                  .textSelection(.enabled)
              }
            }
          } header: {
            Text("Agent").ledgerSectionLabel()
          } footer: {
            Text(workspaceDescription)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.foreground)
          }
        }

        if harness == .whelkHub || harness == .acpDsh {
          Section {
            DisclosureGroup(isExpanded: $showModelOverride) {
              ForEach(modelsForSelectedServer, id: \.self) { id in
                Button {
                  agentModel = (agentModel == id) ? "" : id
                } label: {
                  HStack {
                    Text(id).font(WhelkFont.data(14)).foregroundStyle(WhelkColor.foreground)
                    Spacer()
                    if agentModel == id {
                      Image(systemName: "checkmark").foregroundStyle(WhelkColor.accent)
                        .accessibilityHidden(true)
                    }
                  }
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(agentModel == id ? .isSelected : [])
              }
              TextField("Model id", text: $agentModel)
                .font(WhelkFont.data(14))
                .noAutocapitalization()
                .autocorrectionDisabled()
                .accessibilityLabel("Model id")
                .accessibilityIdentifier("arm-model-field")
            } label: {
              Text("Model (optional)").ledgerSectionLabel()
            }
          } footer: {
            Text(
              "The server routes each turn by default. Set a model only to pin one. whelk/code and whelk/general are its own routes."
            )
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
          }
        }

        if mode.isExisting {
          Section {
            if isLoadingSeed {
              HStack(spacing: 8) {
                ProgressView()
                Text("Summarizing the chat…")
                  .foregroundStyle(WhelkColor.foreground)
              }
            } else {
              TextEditor(text: $seed)
                .frame(minHeight: 132)
                .scrollContentBackground(.hidden)
                .padding(6)
                .ledgerCard()
                .overlay(alignment: .topLeading) {
                  if seed.isEmpty {
                    Text("Describe the task in a sentence.")
                      .foregroundStyle(WhelkColor.foreground)
                      .padding(.horizontal, 10)
                      .padding(.vertical, 14)
                      .allowsHitTesting(false)
                      .accessibilityHidden(true)
                  }
                }
                .accessibilityLabel("Agent task")
                .accessibilityIdentifier("arm-seed-field")
            }
          } header: {
            Text("What should the agent do?").ledgerSectionLabel()
          } footer: {
            Text(
              "Auto-summarized from this conversation by its own model, on your endpoint. Edit it before you add the workspace."
            )
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
          }
        }

        if harness == .whelkHub {
          Section {
            Picker(selection: $rung) {
              ForEach(ApprovalRung.allCases) { rung in
                Text(Self.title(of: rung)).tag(rung)
                  .disabled(!appEnvironment.allowsRung(rung))
              }
            } label: {
              Text("Asks before")
            }
            .accessibilityIdentifier("arm-approval-rung")
          } header: {
            Text("Approval").ledgerSectionLabel()
          } footer: {
            VStack(alignment: .leading, spacing: 4) {
              Text(
                "The workspace grants these tools: read and edit files, run commands, build and test, and search."
              )
              Text(Self.meaning(of: rung))
              if let notice = appEnvironment.autonomyNotice {
                ManagedPolicyNotice(notice)
              }
            }
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
          }
        }

        if harness == .whelkHub, !mcpServers.isEmpty || mcpServersUnread != nil {
          Section {
            ForEach(mcpServers) { server in
              Toggle(isOn: mcpBinding(server.name)) {
                VStack(alignment: .leading, spacing: 2) {
                  Text(server.name)
                    .font(WhelkFont.data(14))
                    .foregroundStyle(WhelkColor.foreground)
                  if let problem = server.problem {
                    Text(problem)
                      .font(WhelkFont.text(.footnote))
                      .foregroundStyle(WhelkColor.foreground)
                  }
                }
              }
              .disabled(!server.healthy)
              .accessibilityIdentifier("arm-mcp-server-\(server.name)")
            }
            if let mcpServersUnread {
              Text(mcpServersUnread)
                .font(WhelkFont.text(.footnote))
                .foregroundStyle(WhelkColor.foreground)
            }
          } header: {
            Text("MCP servers").ledgerSectionLabel()
          } footer: {
            Text(
              "Each server you turn on adds its tools to this session. None is added unless you turn it on."
            )
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
          }
        }

        if !exposure.isEmpty {
          Section {
            Text(exposure)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.foreground)
              .accessibilityIdentifier("arm-exposure")
          } header: {
            Text("Cost").ledgerSectionLabel()
          }
        }

        if let armError {
          Section {
            Text(armError)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.danger)
              .accessibilityIdentifier("arm-error")
          }
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 460, idealWidth: 520, minHeight: mode.isExisting ? 460 : 300)
      #endif
      .scrollContentBackground(.hidden)
      .scrollDismissesKeyboard(.interactively)
      .background(WhelkColor.background)
      .navigationTitle(mode.isExisting ? "Add a Workspace" : "New Work Session")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
            .disabled(isArming)
            .keyboardShortcut(.cancelAction)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button(mode.isExisting ? "Add" : "Start") { confirm() }
            .disabled(!canArm || isArming || isLoadingSeed)
            .accessibilityIdentifier("arm-and-go-button")
            .keyboardShortcut(.defaultAction)
        }
      }
      .overlay {
        if isArming {
          ProgressView().controlSize(.large)
        }
      }
    }
    .task {
      rung = appEnvironment.cappedRung(rung) ?? rung
      await observeAgentServers()
    }
    .task {
      guard case .existing(let id) = mode else { return }
      isLoadingSeed = true
      seed = await appEnvironment.seedSummary(for: id)
      isLoadingSeed = false
    }
    .task(id: selectedServerID) {
      workspaceDraft = selectedServer?.workspace ?? ""
      await loadExposure()
    }
    .task(id: selectedServerID) {
      await loadMcpServers()
    }
    .task(id: selectedServerID) {
      await loadWorkspaces()
    }
  }

  static func workspaceSource(_ source: String) -> String {
    switch source {
    case "configured":
      return String(
        localized: "the server's workspace",
        comment: "Labels the configured workspace in the arm sheet's workspace picker.")
    default:
      return String(
        localized: "a recent session",
        comment: "Labels a recently used workspace in the arm sheet's workspace picker.")
    }
  }

  private func loadWorkspaces() async {
    knownWorkspaces = []
    workspacesUnread = nil
    guard harness == .whelkHub, let host = selectedHost else { return }
    do {
      knownWorkspaces = try await WhelkHubAdapter.workspaces(
        baseURL: host, token: appEnvironment.hubBearer(forHost: host),
        member: appEnvironment.agentToken(forHost: host))
    } catch {
      workspacesUnread = String(
        localized:
          "This server's workspaces could not be read. Type the path in the field below.",
        comment: "Shown on the arm sheet when GET /workspaces fails."
      )
    }
  }

  private func mcpBinding(_ name: String) -> Binding<Bool> {
    Binding(
      get: { pickedMcpServers.contains(name) },
      set: { isOn in
        if isOn {
          pickedMcpServers.insert(name)
        } else {
          pickedMcpServers.remove(name)
        }
      }
    )
  }

  private var chosenMcpServers: [String] {
    guard harness == .whelkHub else { return [] }
    return WhelkHubAdapter.pickedMcpServers(mcpServers, picked: pickedMcpServers)
  }

  private func loadMcpServers() async {
    mcpServers = []
    pickedMcpServers = []
    mcpServersUnread = nil
    guard harness == .whelkHub, let host = selectedHost else { return }
    do {
      mcpServers = try await WhelkHubAdapter.mcpServers(
        baseURL: host, token: appEnvironment.hubBearer(forHost: host),
        member: appEnvironment.agentToken(forHost: host))
    } catch {
      mcpServersUnread = String(
        localized:
          "This server's MCP servers could not be read. The session can still start without them.",
        comment: "Shown on the arm sheet when GET /mcp/servers fails."
      )
    }
  }

  private func saveWorkspace(_ path: String) {
    guard let id = selectedServer?.id else { return }
    _ = appEnvironment.setServerWorkspace(path, for: id)
  }

  private func saveTypedWorkspace() {
    let path: String?
    do {
      path = try workspacePath(raw: workspaceDraft)
    } catch {
      armError = String(
        localized: "The workspace must be an absolute path, or start with ~.",
        comment: "Shown when the typed workspace path is relative.")
      return
    }
    guard let path else { return }
    saveWorkspace(path)
  }

  private func loadExposure() async {
    exposure = ""
    guard harness == .whelkHub, let host = selectedHost else {
      return
    }
    let token = appEnvironment.hubBearer(forHost: host)
    guard
      let offered = try? await WhelkHubAdapter.catalog(
        baseURL: host, token: token, member: appEnvironment.agentToken(forHost: host))
    else {
      return
    }
    let catalog = offered.filter { appEnvironment.allowsConnector($0.id) }
    let priced = catalog.map {
      PricedConnector(id: $0.id, displayName: $0.displayName, costMicros: $0.costMicros)
    }
    let answer = armExposure(
      connectors: priced,
      enabled: catalog.map(\.id),
      capMicros: 0
    )
    exposure = Self.exposureSentence(answer)
  }

  static func exposureSentence(_ exposure: ArmExposure) -> String {
    guard exposure.paidConnectors > 0 else { return "" }
    let count = Int(exposure.paidConnectors)
    if exposure.cappedToNothing {
      return String(
        localized:
          "\(count) of this server's connectors can charge for a call. No paid call runs until you set a spend cap on a loop, so adding a workspace spends nothing.",
        comment: "Shown on the arm sheet when the server offers paid connectors and no cap is set."
      )
    }
    return String(
      localized:
        "\(count) of this server's connectors can charge for a call, and the dearest one call costs \(spendLabel(micros: exposure.worstCallMicros)). The loop's spend cap is what bounds the total.",
      comment:
        "Shown on the arm sheet when the server offers paid connectors and a cap allows spending."
    )
  }

  private var serverBinding: Binding<String> {
    Binding(
      get: { selectedServer?.id.rawValue ?? "" },
      set: { selectedServerID = $0.isEmpty ? nil : ServerID($0) }
    )
  }

  private func observeAgentServers() async {
    do {
      let store = appEnvironment.servers
      for try await list in store.observeAgentServers() {
        agentServers = list
        if selectedServerID == nil || !list.contains(where: { $0.id == selectedServerID }) {
          selectedServerID = list.first?.id
        }
      }
    } catch {
    }
  }

  private func hostLabel(_ url: URL) -> String {
    guard let host = url.host else { return url.absoluteString }
    return host + (url.port.map { ":\($0)" } ?? "")
  }

  private var canArm: Bool {
    guard selectedHost != nil, harness != nil else { return false }
    return harness != .pi || piHostReady
  }

  private var missingHostMessage: String {
    if harness == .pi, !piHostReady {
      return String(
        localized:
          "This pi host has no private key. Add one in Settings first.",
        comment: "Shown in the arm sheet when the pi host has no SSH key.")
    }
    return String(
      localized: "Add a Whelk Server in Settings first.",
      comment: "Shown in the sheet when no Whelk Server is configured.")
  }

  private var workspaceDescription: String {
    let machine = selectedHost?.host
    if let workspace = selectedServer?.workspace, !workspace.isEmpty {
      guard let machine else {
        return String(
          localized: "The agent runs in \(workspace) on the configured host.",
          comment:
            "Shown under the workspace field when the server has no host name. The placeholder is a path."
        )
      }
      return String(
        localized: "The agent runs in \(workspace) on \(machine).",
        comment: "Shown under the workspace field. The placeholders are a path and a host name.")
    }
    switch harness {
    case .opencode:
      guard let machine else {
        return String(
          localized:
            "The agent runs in the OpenCode server's own working directory on the configured host.",
          comment: "Shown under the workspace field for an OpenCode server with no host name.")
      }
      return String(
        localized: "The agent runs in the OpenCode server's own working directory on \(machine).",
        comment:
          "Shown under the workspace field for an OpenCode server. The placeholder is a host name.")
    case .pi:
      return String(
        localized: "Set a workspace for this pi host in Settings.",
        comment: "Shown under the workspace field for a pi host with no workspace.")
    case .whelkHub, .acpDsh:
      return
        String(
          localized:
            "Set a workspace in the field above, or give each context its own in Projects. There is no safe default for it to fall back to.",
          comment: "Shown under the workspace field for a Whelk Server with no workspace.")
    case nil:
      return String(
        localized: "Add a Whelk Server in Settings.",
        comment: "Shown under the workspace field when no agent server is configured.")
    }
  }

  private func confirm() {
    guard let host = selectedHost, let harness else {
      armError = String(
        localized: "Add a Whelk Server in Settings first.",
        comment: "Shown when somebody arms a conversation with no agent server.")
      return
    }
    if harness == .pi, !piHostReady {
      armError = String(
        localized: "Configure this pi host's private key in Settings first.",
        comment: "Shown when somebody arms a conversation on a pi host with no SSH key.")
      return
    }
    let git = harness == .whelkHub ? gitSource : nil
    let workspace: String?
    if git != nil {
      workspace = nil
    } else if harness == .whelkHub || harness == .acpDsh {
      let typed: String?
      do {
        typed = try workspacePath(raw: workspaceDraft)
      } catch {
        armError = String(
          localized: "The workspace must be an absolute path, or start with ~.",
          comment: "Shown when the typed workspace path is relative.")
        return
      }
      if let typed, typed != (selectedServer?.workspace ?? "") {
        saveWorkspace(typed)
      }
      workspace = typed ?? selectedServer?.workspace
    } else {
      workspace = selectedServer?.workspace
    }
    armError = nil
    isArming = true
    Task {
      do {
        switch mode {
        case .create:
          let record = try await appEnvironment.createArmedConversation(
            harness: harness, host: host, workspace: workspace,
            modelEndpoint: chosenEndpoint, model: chosenModel,
            title: String(
              localized: "Work Session",
              comment: "Default title for a newly armed Work session, before it is renamed."
            ),
            mcpServers: chosenMcpServers,
            policy: chosenRung,
            git: git
          )
          onArmed(record.id)
        case .existing(let id):
          let trimmed = seed.trimmingCharacters(in: .whitespacesAndNewlines)
          try await appEnvironment.arm(
            conversation: id, harness: harness, host: host,
            workspace: workspace, seed: trimmed.isEmpty ? nil : trimmed,
            modelEndpoint: chosenEndpoint, model: chosenModel,
            mcpServers: chosenMcpServers,
            policy: chosenRung,
            git: git
          )
          onArmed(id)
        }
        dismiss()
      } catch let error as AdapterError {
        armError = error.userMessage
        isArming = false
      } catch {
        armError = String(
          localized: "Couldn't reach your server. Check its address in Settings.",
          comment: "Shown when the server did not answer while arming.")
        isArming = false
      }
    }
  }
}
