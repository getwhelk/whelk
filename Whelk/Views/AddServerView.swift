import SwiftUI
import WhelkKit

struct AddServerView: View {
  var existing: ServerConfig?
  var preset: Dialect?
  var agentPreset: ServerKind?
  var initialType: ServerTypeChoice?
  var initialDiscovered: DiscoveredEndpoint?
  var onFinish: (() -> Void)?
  var embedded: Bool = false

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var type: ServerTypeChoice = .dialect(.lmStudio)
  @State private var name = ""
  @State private var urlText = ""
  @State private var apiKey = ""
  @State private var apiKeyChanged = false
  @State private var testState: TestState = .idle
  @State private var discoveredModels: [ModelInfo] = []
  @State private var defaultModel: String?
  @State private var workspace = ""
  @State private var modelOverride = ""

  enum TestState: Equatable {
    case idle
    case testing
    case success(count: Int)
    case reached(name: String, version: String, note: String?)
    case failure(String)
  }

  var body: some View {
    if embedded {
      formBody
    } else {
      NavigationStack { formBody }
    }
  }

  private var formBody: some View {
    Group {
      Form {
        Section {
          Picker("Type", selection: $type) {
            ForEach(typeOptions) { option in
              Text(option.displayName).tag(option)
            }
          }
          .accessibilityIdentifier("server-type-picker")
          .onChange(of: type) {
            if urlText.isEmpty, let url = type.defaultURL {
              urlText = url
            }
          }
        } header: {
          Text("Server Type").ledgerSectionLabel()
        } footer: {
          if let notice = appEnvironment.cloudOffNotice {
            ManagedPolicyNotice(notice)
          }
        }

        Section {
          TextField("Name", text: $name, prompt: Text(type.displayName))
            .accessibilityLabel("Server name")
            .accessibilityIdentifier("server-name-field")
          TextField(
            "Base URL",
            text: $urlText,
            prompt: Text(placeholderURL)
          )
          .urlKeyboard()
          .noAutocapitalization()
          .autocorrectionDisabled()
          .accessibilityLabel("Base URL")
          .accessibilityIdentifier("server-url-field")
          SecureField(
            "API Key",
            text: $apiKey,
            prompt: Text(apiKeyPrompt)
          )
          .onChange(of: apiKey) { apiKeyChanged = true }
          .accessibilityLabel("API key")
          .accessibilityIdentifier("server-key-field")
          ServerExposureNotice(urlText: urlText)
        }

        if type.isAgent, !showsConnectionSection, case .failure(let message) = testState {
          Section {
            Text(message)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.danger)
          }
        }

        if type.isAgent {
          Section {
            TextField(
              type.kind == .whelkHub ? "Workspace" : "Workspace (optional)", text: $workspace
            )
            .noAutocapitalization()
            .autocorrectionDisabled()
            .accessibilityLabel("Workspace")
            .accessibilityIdentifier("server-workspace-field")
            TextField("Model: provider/model (optional)", text: $modelOverride)
              .noAutocapitalization()
              .autocorrectionDisabled()
              .accessibilityLabel("Model override")
              .accessibilityIdentifier("server-agent-model-field")
          } header: {
            Text("Agent").ledgerSectionLabel()
          } footer: {
            Text(agentFooter)
          }
        }

        if showsConnectionSection {
          Section {
            Button(action: testConnection) {
              switch testState {
              case .idle:
                Text("Test Connection")
              case .testing:
                HStack {
                  ProgressView()
                  Text("Testing…")
                }
              case .success(let count):
                Label(
                  "Connected. \(count) model\(count == 1 ? "" : "s")",
                  systemImage: "checkmark.circle.fill"
                )
                .foregroundStyle(WhelkColor.success)
              case .reached(let name, let version, let note):
                VStack(alignment: .leading, spacing: 4) {
                  if name.isEmpty {
                    Label("Connected to the server.", systemImage: "checkmark.circle.fill")
                      .foregroundStyle(WhelkColor.success)
                  } else if version.isEmpty {
                    Label("Connected to \(name).", systemImage: "checkmark.circle.fill")
                      .foregroundStyle(WhelkColor.success)
                  } else {
                    Label("Connected to \(name) \(version).", systemImage: "checkmark.circle.fill")
                      .foregroundStyle(WhelkColor.success)
                  }
                  if let note {
                    Text(note)
                      .font(WhelkFont.text(.footnote))
                      .foregroundStyle(WhelkColor.caution)
                      .accessibilityIdentifier("server-test-note")
                  }
                }
              case .failure:
                Text("Test Connection")
              }
            }
            .disabled(testState == .testing)

            if case .failure(let message) = testState {
              Text(message)
                .font(WhelkFont.text(.footnote))
                .foregroundStyle(WhelkColor.danger)
            }
          } header: {
            Text("Connection").ledgerSectionLabel()
          }
        }

        if !type.isAgent, !discoveredModels.isEmpty {
          Section {
            Picker("Model", selection: $defaultModel) {
              ForEach(discoveredModels) { model in
                Text(model.id).tag(String?.some(model.id))
              }
            }
            .pickerStyle(.inline)
            .labelsHidden()
          } header: {
            Text("Default Model").ledgerSectionLabel()
          }
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 460, idealWidth: 500, minHeight: 380)
      #endif
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .navigationTitle(existing == nil ? "Add Server" : "Edit Server")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save", action: save)
            .disabled(normalizedURL == nil)
        }
      }
      .onAppear(perform: populateFromExisting)
    }
  }

  private var placeholderURL: String {
    switch type {
    case .anthropic: "https://api.anthropic.com"
    case .openRouter: "https://openrouter.ai/api/v1"
    case .dialect(let dialect): "http://mac-studio.local:\(dialect.defaultPort ?? 1234)"
    case .agent(.opencode): "http://mac-studio.local:4096"
    case .agent: "http://mac-studio.local:41235"
    }
  }

  private var typeOptions: [ServerTypeChoice] {
    // One address form serves every kind the guided flow adds, so each kind is
    // in the list. A Whelk Server heads it, then the direct runtimes, the cloud
    // exits, and the other agent backend.
    ([.agent(.whelkHub)] + Dialect.allCases.map(ServerTypeChoice.dialect)
      + [.anthropic, .openRouter, .agent(.opencode)])
      .filter { appEnvironment.allowsServerKind($0.kind) || $0 == type }
  }

  private var agentFooter: LocalizedStringKey {
    switch type {
    case .agent(.opencode):
      "Point Whelk at an `opencode serve` instance to drive coding sessions. The model override (e.g. lm-studio/qwen3-coder-next-mlx) covers servers whose configured default isn't available. Leave the workspace empty to use the server's own working directory."
    case .agent(.whelkHub):
      "Whelk's first-party agent backend, running on your server. The API key is the server's own token, the one it was started with (`WHELK_SERVER_TOKEN`). The server refuses chat, Work and admin requests without it. Test Connection checks the address, the token and the version together. It self-configures which model it drives, so the override is rarely needed. The workspace is the directory on the server the agent reads and writes. Leave it empty to use this server for chat only, and set one when you add a workspace to a conversation."
    default:
      "Where the agent runs, and which model it drives."
    }
  }

  private var normalizedURL: URL? {
    URL(userEntered: urlText)
  }

  private func populateFromExisting() {
    if let existing {
      type =
        switch existing.kind {
        case .anthropic: .anthropic
        case .openAICompat, .onDevice: .dialect(existing.dialect)
        case .opencode, .whelkHub, .pi, .acpDsh: .agent(existing.kind)
        }
      name = existing.name
      urlText = existing.baseURL.absoluteString
      discoveredModels = existing.cachedModels
      defaultModel = existing.defaultModel
      workspace = existing.workspace ?? ""
      modelOverride = existing.defaultModel ?? ""
    } else if let agentPreset {
      type = .agent(agentPreset)
    } else if let preset {
      type = .dialect(preset)
      if urlText.isEmpty, let url = ServerTypeChoice.dialect(preset).defaultURL {
        urlText = url
      }
    } else if let initialType {
      type = initialType
      if urlText.isEmpty, let url = initialType.defaultURL {
        urlText = url
      }
    } else if let initialDiscovered {
      useDiscovered(initialDiscovered)
    }
  }

  private func useDiscovered(_ endpoint: DiscoveredEndpoint) {
    if endpoint.isWhelkServer {
      type = .agent(.whelkHub)
      if name.isEmpty {
        name = String(
          localized: "Whelk Server", comment: "Default name for a discovered Whelk Server.")
      }
    } else {
      type = .dialect(endpoint.suggestedDialect)
      if name.isEmpty { name = endpoint.suggestedDialect.displayName }
    }
    urlText = endpoint.url.absoluteString
    testState = .idle
    discoveredModels = []
    testConnection()
  }

  private func testConnection() {
    guard let url = normalizedURL else {
      testState = .failure(
        urlText.trimmingCharacters(in: .whitespaces).isEmpty
          ? String(
            localized: "Enter the server's address first, like \(placeholderURL).",
            comment: "Shown when Test Connection is used with no address typed."
          )
          : String(
            localized:
              "That address can't be read. It needs a host and a port, like \(placeholderURL).",
            comment: "Shown when Test Connection is used with an address that does not parse."
          )
      )
      return
    }
    if type.kind == .whelkHub {
      testHub(url: url)
      return
    }
    guard !type.isAgent else { return }
    testState = .testing
    let key = effectiveAPIKey
    let type = type
    Task {
      do {
        let adapter: any InferenceAdapter =
          switch type.kind {
          case .anthropic:
            AnthropicCompatAdapter(baseURL: url, apiKey: key, wire: RustAnthropicWire())
          case .openAICompat:
            OpenAICompatAdapter(
              baseURL: url, apiKey: key, dialect: type.dialect, wire: RustChatWire())
          case .onDevice, .opencode, .whelkHub, .pi, .acpDsh: FoundationModelsChatSession()
          }
        let models = try await adapter.models()
        discoveredModels = models
        if defaultModel == nil {
          defaultModel = models.first?.id
        }
        testState = .success(count: models.count)
      } catch let error as AdapterError {
        testState = .failure(error.userMessage)
      } catch {
        testState = .failure(
          String(
            localized: "Couldn't reach the server. Check the address and try again.",
            comment: "Shown when a chat server does not answer a connection test."
          )
        )
      }
    }
  }

  private func testHub(url: URL) {
    testState = .testing
    let token = effectiveAPIKey
    Task {
      do {
        let handshake = try await WhelkHubAdapter.verify(baseURL: url, token: token)
        // The server is up. Whether it can answer a chat is a second question,
        // and a server with no upstreams answers it with a sentence that names
        // the fix — which is worth more here than on the first message.
        var note: String?
        do {
          discoveredModels = try await OpenAICompatAdapter(
            baseURL: url, apiKey: token, dialect: .generic, wire: RustChatWire()
          ).models()
        } catch let error as AdapterError {
          discoveredModels = []
          note = error.userMessage
        }
        testState = .reached(name: handshake.name, version: handshake.version, note: note)
      } catch let error as AdapterError {
        testState = .failure(error.userMessage)
      } catch {
        testState = .failure(
          String(
            localized: "Couldn't reach the server. Check the address and try again.",
            comment: "Shown when a Whelk Server does not answer a connection test."
          )
        )
      }
    }
  }

  private var showsConnectionSection: Bool {
    !type.isAgent || type.kind == .whelkHub
  }

  private var apiKeyPrompt: LocalizedStringKey {
    if existing?.hasAPIKey == true { return "••••• (unchanged)" }
    return type.isAgent ? "The server's token" : "Optional"
  }

  private var effectiveAPIKey: String? {
    if apiKeyChanged {
      return apiKey.isEmpty ? nil : apiKey
    }
    guard let existing else { return nil }
    return try? appEnvironment.servers.apiKey(for: existing.id)
  }

  private func save() {
    guard let url = normalizedURL else { return }
    if let refusal = appEnvironment.serverEditRefusal(kind: type.kind, url: url, existing: existing)
    {
      testState = .failure(refusal)
      return
    }
    let resolvedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
    var config = existing ?? ServerConfig(name: "", baseURL: url)
    config.name = resolvedName.isEmpty ? type.displayName : resolvedName
    config.baseURL = url
    config.kind = type.kind
    config.dialect = type.dialect
    if type.isAgent {
      let resolvedWorkspace: String?
      do {
        resolvedWorkspace = try workspacePath(raw: workspace)
      } catch {
        testState = .failure(
          String(
            localized: "The workspace must be an absolute path, or start with ~.",
            comment: "Shown when the typed workspace path is relative.")
        )
        return
      }
      let trimmedModel = modelOverride.trimmingCharacters(in: .whitespacesAndNewlines)
      config.workspace = resolvedWorkspace
      config.defaultModel =
        if !trimmedModel.isEmpty {
          trimmedModel
        } else if existing == nil {
          discoveredModels.first?.id
        } else {
          nil
        }
    } else {
      config.defaultModel = defaultModel
    }
    if !discoveredModels.isEmpty {
      config.cachedModels = discoveredModels
    }
    do {
      if apiKeyChanged {
        try appEnvironment.servers.save(config, apiKey: .some(apiKey.isEmpty ? nil : apiKey))
      } else {
        try appEnvironment.servers.save(config)
      }
      if let onFinish { onFinish() } else { dismiss() }
    } catch {
      testState = .failure(
        String(
          localized: "Couldn't save the server. Try again.",
          comment: "Shown when writing a server to the roster fails."
        )
      )
    }
  }
}

enum ServerTypeChoice: Hashable, Identifiable {
  case dialect(Dialect)
  case anthropic
  case openRouter
  case agent(ServerKind)

  static var allCases: [ServerTypeChoice] {
    Dialect.allCases.map(ServerTypeChoice.dialect) + [.anthropic, .openRouter]
      + ServerTypeChoice.agentCases
  }

  static let agentCases: [ServerTypeChoice] = [.agent(.opencode), .agent(.whelkHub)]

  var id: String {
    switch self {
    case .dialect(let dialect): dialect.rawValue
    case .anthropic: "anthropic"
    case .openRouter: "openrouter"
    case .agent(let kind): kind.rawValue
    }
  }

  var displayName: String {
    switch self {
    case .dialect(let dialect): dialect.displayName
    case .anthropic:
      String(
        localized: "Anthropic (Claude, cloud)",
        comment:
          "A server type in the picker. Keep the provider and model names. Translate the word cloud."
      )
    case .openRouter:
      String(
        localized: "OpenRouter (cloud)",
        comment:
          "A server type in the picker. Keep the provider name. Translate the word cloud."
      )
    case .agent(let kind): kind.displayName
    }
  }

  var kind: ServerKind {
    switch self {
    case .dialect, .openRouter: .openAICompat
    case .anthropic: .anthropic
    case .agent(let kind): kind
    }
  }

  var dialect: Dialect {
    if case .dialect(let dialect) = self { dialect } else { .generic }
  }

  var defaultURL: String? { defaultURL(localhostCanServe: Self.localhostCanServe) }

  static var localhostCanServe: Bool {
    #if os(macOS)
      true
    #else
      false
    #endif
  }

  func defaultURL(localhostCanServe: Bool) -> String? {
    switch self {
    case .anthropic: return "https://api.anthropic.com"
    case .openRouter: return "https://openrouter.ai/api/v1"
    case .dialect(let dialect):
      guard localhostCanServe else { return nil }
      return dialect.defaultPort.map { "http://localhost:\($0)" }
    case .agent: return nil
    }
  }

  var isAgent: Bool { kind.isAgentBackend }
}
