import SwiftUI
import WhelkKit

enum SettingsCategory: String, Hashable, CaseIterable {
  case whelkServer
  case inference
  case models
  case agents
  case presets
  case devices
  case dataPrivacy
  case appearance
  case about

  var title: String {
    switch self {
    case .whelkServer: return String(localized: "Whelk Server", comment: "Settings category.")
    case .inference: return String(localized: "Inference", comment: "Settings category.")
    case .models: return String(localized: "Models", comment: "Settings category.")
    case .agents: return String(localized: "Agents", comment: "Settings category.")
    case .presets: return String(localized: "Presets", comment: "Settings category.")
    case .devices: return String(localized: "Devices & Sync", comment: "Settings category.")
    case .dataPrivacy: return String(localized: "Privacy & Data", comment: "Settings category.")
    case .appearance: return String(localized: "Appearance", comment: "Settings category.")
    case .about: return String(localized: "About", comment: "Settings category.")
    }
  }

  var symbol: String {
    switch self {
    case .whelkServer: return "shippingbox"
    case .inference: return "cpu"
    case .models: return "square.stack.3d.up"
    case .agents: return "sparkles"
    case .presets: return "person.crop.rectangle.stack"
    case .devices: return "laptopcomputer.and.iphone"
    case .dataPrivacy: return "lock.doc"
    case .appearance: return "paintpalette"
    case .about: return "info.circle"
    }
  }

  init(_ section: LinkSettingsSection) {
    switch section {
    case .server: self = .whelkServer
    case .sync: self = .devices
    case .appearance: self = .appearance
    case .privacy: self = .dataPrivacy
    }
  }
}

struct SettingsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @AppStorage(SettingsKeys.routingPreference) private var routingPreference = RoutingPreference
    .automatic
  @AppStorage(SettingsKeys.appearance) private var appearance: AppearanceChoice = .system
  @AppStorage(SettingsKeys.units) private var units: UnitSystem = .system
  @AppStorage(SettingsKeys.diffPalette) private var diffPalette = diffPaletteWire(palette: .default)
  @AppStorage(SettingsKeys.approvalPolicy) private var approvalPolicy =
    SetupState.Approvals.recommended.stored
  @AppStorage(SettingsKeys.hapticsEnabled) private var hapticsEnabled = true
  @AppStorage(SettingsKeys.readAloud) private var readAloud = true
  @AppStorage(SettingsKeys.defaultSystemPrompt) private var defaultSystemPrompt = ""
  @AppStorage(SettingsKeys.imageServerURL) private var imageServerURL = ""
  @AppStorage(SettingsKeys.imageDialect) private var imageDialect = ImageDialect.openAICompatible
    .rawValue
  @AppStorage(SettingsKeys.imageModel) private var imageModel = ""
  @AppStorage(SettingsKeys.routingRules) private var routingRulesJSON = ""
  @AppStorage(SettingsKeys.automaticRouting) private var automaticRouting = false
  @AppStorage(SettingsKeys.spotlightIndexing) private var spotlightIndexing = false
  @AppStorage(SettingsKeys.siriFullAnswers) private var siriFullAnswers = false
  #if os(iOS) || os(macOS)
    @AppStorage(SettingsKeys.wakePushEnabled) private var wakePushEnabled = false
    @AppStorage(SettingsKeys.alertQuestion) private var alertQuestion = true
  #endif
  @AppStorage(SettingsKeys.piHostURL) private var piHostURL = ""
  #if os(macOS)
    @AppStorage(SettingsKeys.quickChatHotKey) private var quickChatHotKey = true
    @AppStorage(SettingsKeys.quickChatFloats) private var quickChatFloats = true
  #endif
  private var servers: [ServerConfig] { (try? appEnvironment.servers.servers()) ?? [] }
  @State private var editingServer: ServerConfig?
  @State private var showAddServer = false
  @State private var showUsage = false
  @State private var showShareRoster = false
  @State private var showServerHealth = false
  @State private var showConnectorSetup = false
  @State private var showPluginStore = false
  @State private var showApprovePartner = false
  @State private var showToolReview = false
  @State private var showPiHostSettings = false
  @State private var showLicenses = false
  @State private var selection: SettingsCategory? = .whelkServer
  @State private var railCollapsed = false
  @State private var columns = NavigationSplitViewVisibility.automatic
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @State private var compactPath: [SettingsCategory] = []
  #endif
  #if os(iOS) || os(macOS)
    @State private var wakeDenialNotice: String?
  #endif

  var body: some View {
    content
      .ledgerSheet(isPresented: $showAddServer) {
        AddServerFlowView().environment(appEnvironment)
      }
      .ledgerSheet(item: $editingServer) { server in
        if server.kind == .pi {
          PiHostSettingsView().environment(appEnvironment)
        } else {
          AddServerView(existing: server).environment(appEnvironment)
        }
      }
      .ledgerSheet(isPresented: $showUsage) {
        MetricsView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showPiHostSettings) {
        PiHostSettingsView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showLicenses) {
        LicensesView()
      }
      .ledgerSheet(isPresented: $showShareRoster) {
        ShareRosterView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showApprovePartner) {
        PartnerGrantView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showToolReview) {
        ToolReviewView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showServerHealth) {
        ServerHealthView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showConnectorSetup) {
        ConnectorSetupView().environment(appEnvironment)
      }
      .ledgerSheet(isPresented: $showPluginStore) {
        PluginStoreView().environment(appEnvironment)
      }
      .background {
        Color.clear
          .task { await selectLinkedCategory() }
          .onChange(of: appEnvironment.settingsCommand) {
            Task { await selectLinkedCategory() }
          }
      }
  }

  @ViewBuilder private var content: some View {
    #if os(macOS)
      splitView
        .frame(minWidth: 680, idealWidth: 760, minHeight: 460, idealHeight: 600)
    #else
      if horizontalSizeClass == .compact {
        NavigationStack(path: $compactPath) {
          compactList
            .navigationTitle("Settings")
            .inlineNavigationTitle()
            .toolbar {
              ToolbarItem(placement: .confirmationAction) {
                Button("Done") { dismiss() }
              }
            }
            .navigationDestination(for: SettingsCategory.self) { category in
              categoryDetail(category)
            }
        }
      } else {
        splitView
      }
    #endif
  }

  private var sidebarVisibility: Binding<NavigationSplitViewVisibility> {
    #if os(macOS)
      .constant(.all)
    #else
      $columns
    #endif
  }

  private var splitView: some View {
    NavigationSplitView(columnVisibility: sidebarVisibility) {
      sidebarList
        .navigationTitle("Settings")
        .inlineNavigationTitle()
        #if os(macOS)
          .toolbar(removing: .sidebarToggle)
        #endif
        #if os(iOS)
          .toolbar {
            ToolbarItem(placement: .confirmationAction) {
              Button("Done") { dismiss() }
            }
          }
        #endif
    } detail: {
      NavigationStack {
        categoryDetail(selection ?? .whelkServer)
          .navigationDestination(for: SettingsCategory.self) { category in
            categoryDetail(category)
          }
      }
    }
  }

  private var visibleCategories: [SettingsCategory] {
    [
      .whelkServer, .inference, .models, .agents, .presets, .devices, .dataPrivacy, .appearance,
      .about,
    ]
  }

  private func categoryRowLabel(_ category: SettingsCategory) -> some View {
    Label {
      Text(category.title)
    } icon: {
      Image(systemName: category.symbol)
        .foregroundStyle(WhelkColor.accent)
    }
  }

  private var sidebarList: some View {
    VStack(spacing: 0) {
      List {
        ForEach(visibleCategories, id: \.self) { category in
          settingsSidebarRow(category)
        }
      }
      .scrollContentBackground(.hidden)
      Divider().overlay(WhelkColor.hairline)
      railToggle
    }
    .background(WhelkColor.background)
    .navigationSplitViewColumnWidth(
      min: railCollapsed ? 60 : 216,
      ideal: railCollapsed ? 60 : 240,
      max: railCollapsed ? 60 : 320
    )
  }

  private var railToggle: some View {
    Button {
      withAnimation(.easeInOut(duration: 0.18)) { railCollapsed.toggle() }
    } label: {
      Image(systemName: railCollapsed ? "chevron.right" : "chevron.left")
        .foregroundStyle(WhelkColor.accent)
        .frame(maxWidth: .infinity, alignment: railCollapsed ? .center : .trailing)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .padding(.horizontal, 12)
    .padding(.vertical, 8)
    .help(railCollapsed ? "Expand the sidebar" : "Collapse the sidebar to icons")
    .accessibilityLabel(railCollapsed ? "Expand the sidebar" : "Collapse the sidebar")
    .accessibilityIdentifier("settings-rail-toggle")
  }

  private func settingsSidebarRow(_ category: SettingsCategory) -> some View {
    let selected = selection == category
    return Button {
      selection = category
    } label: {
      HStack(spacing: 10) {
        Rectangle()
          .fill(selected ? WhelkColor.accent : Color.clear)
          .frame(width: 2)
        Image(systemName: category.symbol)
          .foregroundStyle(WhelkColor.accent)
          .frame(width: 22)
        if !railCollapsed {
          Text(category.title)
            .foregroundStyle(WhelkColor.foreground)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .help(railCollapsed ? category.title : "")
    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: railCollapsed ? 0 : 10))
    .listRowBackground(selected ? WhelkColor.surface : Color.clear)
    .accessibilityAddTraits(selected ? [.isSelected] : [])
    .accessibilityLabel(category.title)
    .accessibilityIdentifier("settings-category-\(category.rawValue)")
  }

  private var compactList: some View {
    List {
      ForEach(visibleCategories, id: \.self) { category in
        NavigationLink(value: category) {
          categoryRowLabel(category)
        }
        .accessibilityIdentifier("settings-category-\(category.rawValue)")
      }
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
  }

  @ViewBuilder private func categoryDetail(_ category: SettingsCategory) -> some View {
    if category == .presets {
      PresetsView { preset in
        appEnvironment.startConversation(from: preset)
        dismiss()
      }
      .environment(appEnvironment)
      .background(WhelkColor.background)
    } else {
      Form {
        switch category {
        case .whelkServer: whelkServerSections
        case .inference: inferenceSections
        case .models: modelsSections
        case .agents: agentsSections
        case .presets: EmptyView()
        case .devices: devicesSections
        case .dataPrivacy: dataPrivacySections
        case .appearance: appearanceSections
        case .about: versionSection
        }
      }
      .formStyle(.grouped)
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .navigationTitle(category.title)
      .inlineNavigationTitle()
    }
  }

  private func selectLinkedCategory() async {
    guard let section = appEnvironment.consumeSettingsSectionToOpen() else { return }
    let category = SettingsCategory(section)
    selection = category
    #if os(iOS)
      if horizontalSizeClass == .compact {
        compactPath = [category]
      }
    #endif
  }

  @ViewBuilder private var whelkServerSections: some View {
    Section {
      ForEach(personalWhelkServers) { server in
        whelkServerRow(server)
      }
      if appEnvironment.canEditServers {
        Button {
          showAddServer = true
        } label: {
          Label("Add a Whelk Server", systemImage: "plus")
        }
        .accessibilityIdentifier("add-server-button")
      }
    } header: {
      if appEnvironment.canEditServers {
        ledgerSectionHeader(
          "Whelk Server",
          help: "A server you run. It answers chat, runs Work, and serves its own models.",
          docs: Self.docsURL)
      } else {
        ledgerSectionHeader("Whelk Server", help: LocalizedStringKey(rosterLockedNotice))
      }
    } footer: {
      if let notice = appEnvironment.managedServerListNotice {
        ManagedPolicyNotice(notice)
      }
    }
    .id(LinkSettingsSection.server)

    ForEach(sharedGroups(of: sharedServers), id: \.team) { group in
      Section {
        ForEach(group.servers) { server in
          endpointRow(server)
        }
      } header: {
        ledgerSectionHeader(
          "Shared by \(group.team)", help: LocalizedStringKey(rosterLockedNotice))
      }
    }

    if appEnvironment.whelkServer() != nil {
      Section {
        Button {
          showServerHealth = true
        } label: {
          Label("Health and models", systemImage: "heart.text.square")
        }
        .accessibilityIdentifier("server-health-button")
        Button {
          showConnectorSetup = true
        } label: {
          Label("Connectors and MCP servers", systemImage: "puzzlepiece.extension")
        }
        .accessibilityIdentifier("connector-setup-button")
        Button {
          showPluginStore = true
        } label: {
          Label("Plugin store", systemImage: "square.grid.2x2")
        }
        .accessibilityIdentifier("plugin-store-button")
        Button {
          showToolReview = true
        } label: {
          Label("Review tools", systemImage: "wrench.and.screwdriver")
        }
        .accessibilityIdentifier("review-tools-button")
        Button {
          showApprovePartner = true
        } label: {
          Label("Approve a partner app", systemImage: "person.badge.key")
        }
        .accessibilityIdentifier("approve-partner-button")
      } header: {
        ledgerSectionHeader("This server")
      }
    }

    if appEnvironment.canEditServers {
      Section {
        Button {
          showShareRoster = true
        } label: {
          Label("Share your servers", systemImage: "qrcode")
        }
        .accessibilityIdentifier("share-roster-button")
      } header: {
        ledgerSectionHeader(
          "Share", help: "Hand someone your servers in one scan. Cloud keys never travel in a code."
        )
      }
    }
  }

  @ViewBuilder private var inferenceSections: some View {
    Section {
      ForEach(personalChatServers) { server in
        serverRow(server)
      }
      if appEnvironment.canEditServers {
        Button {
          showAddServer = true
        } label: {
          Label("Add a source", systemImage: "plus")
        }
        .accessibilityIdentifier("add-inference-button")
        if OnDeviceModel.isAvailable, !servers.contains(where: { $0.kind == .onDevice }) {
          Button {
            try? appEnvironment.addOnDeviceModel()
          } label: {
            Label("Add on-device model", systemImage: "apple.logo")
          }
          .accessibilityIdentifier("add-on-device-button")
        }
      }
    } header: {
      if appEnvironment.canEditServers {
        ledgerSectionHeader(
          "Inference",
          help:
            "Where answers are computed: on this device, a runtime you run, or a cloud provider.")
      } else {
        ledgerSectionHeader("Inference", help: LocalizedStringKey(rosterLockedNotice))
      }
    } footer: {
      VStack(alignment: .leading, spacing: 4) {
        if let notice = appEnvironment.managedServerListNotice {
          ManagedPolicyNotice(notice)
        }
        if let notice = appEnvironment.cloudOffNotice {
          ManagedPolicyNotice(notice)
        }
      }
    }

    if appEnvironment.canEditServers {
      Section {
        TextField("http://mac-studio.local:7860", text: $imageServerURL)
          .noAutocapitalization()
          .autocorrectionDisabled()
          .urlKeyboard()
          .accessibilityIdentifier("image-server-url-field")
        Picker("Type", selection: $imageDialect) {
          ForEach(ImageDialect.allCases, id: \.rawValue) { dialect in
            Text(dialect.displayName).tag(dialect.rawValue)
          }
        }
        .accessibilityIdentifier("image-dialect-picker")
        TextField("Model (optional)", text: $imageModel)
          .noAutocapitalization()
          .autocorrectionDisabled()
          .accessibilityIdentifier("image-model-field")
        ServerExposureNotice(urlText: imageServerURL)
      } header: {
        ledgerSectionHeader(
          "Image generation",
          help: "A server that turns a prompt into an image. Leave empty to hide it.")
      }
    }
  }

  @ViewBuilder private var modelsSections: some View {
    if chatServers.isEmpty {
      Section {
        Text("Add an inference source to choose which model answers.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      } header: {
        ledgerSectionHeader("Models")
      }
    } else {
      modelRoutingSection
    }
  }

  @ViewBuilder private var agentsSections: some View {
    Section {
      ForEach(personalOtherAgentServers) { server in
        serverRow(server)
      }
      if appEnvironment.canEditServers {
        Button {
          showAddServer = true
        } label: {
          Label("Add a Work backend", systemImage: "plus")
        }
        .accessibilityIdentifier("add-agent-button")
        Button {
          showPiHostSettings = true
        } label: {
          Label(
            hasPiServer ? "Edit pi Host (SSH)" : "Add pi Host (SSH)",
            systemImage: "terminal"
          )
        }
        .accessibilityIdentifier("pi-host-settings-button")
      }
    } header: {
      ledgerSectionHeader(
        "Where Work runs",
        help: "The backend that runs the agent: opencode, pi over SSH, or a Whelk Server.")
    }

    if !chatServers.isEmpty {
      approvalsSection
    }

    #if os(iOS) || os(macOS)
      wakeSection
    #endif

    Section {
      TextField(
        "Used unless a chat overrides it",
        text: $defaultSystemPrompt,
        axis: .vertical
      )
      .lineLimit(2...6)
    } header: {
      ledgerSectionHeader(
        "Starting instructions",
        help: "Empty by default. Each new chat starts with this, until it sets its own.")
    }
  }

  @ViewBuilder private var devicesSections: some View {
    #if !DIRECT_BUILD
      PrivateNetworkSection()
    #endif

    CrossDeviceSyncSection()
      .id(LinkSettingsSection.sync)

    SeatSection()

    #if os(macOS)
      TerminalClientSection()
    #endif
  }

  @ViewBuilder private var dataPrivacySections: some View {
    Section {
      Button {
        showUsage = true
      } label: {
        Label("Usage & Costs", systemImage: "chart.bar")
      }
      .accessibilityIdentifier("usage-button")
    } header: {
      ledgerSectionHeader(
        "The record",
        help:
          "Per-model tokens, latency, and cloud-cost estimates, folded from your on-device history. Never leaves the device."
      )
    }

    RecordArchiveSection()

    spotlightSection

    siriAnswersSection

    privacySection
      .id(LinkSettingsSection.privacy)
  }

  private var siriAnswersSection: some View {
    Section {
      Toggle("Let Siri read full answers", isOn: $siriFullAnswers)
        .accessibilityIdentifier("siri-full-answers-toggle")
    } header: {
      Text("Siri answers").ledgerSectionLabel()
    } footer: {
      Text(
        "When on, asking Whelk through Siri sends your question and reads the answer back in Siri. Siri can process that answer on Apple's servers. When off, the answer shows only in Whelk."
      )
    }
  }

  private var spotlightSection: some View {
    Section {
      Toggle("Find Whelk in Spotlight and Siri", isOn: $spotlightIndexing)
        .accessibilityIdentifier("spotlight-indexing-toggle")
        .onChange(of: spotlightIndexing) { _, _ in
          appEnvironment.refreshSpotlight()
        }
    } header: {
      Text("Spotlight and Siri").ledgerSectionLabel()
    } footer: {
      Text(
        "Whelk adds the title and a short summary of each chat, Work session and saved agent to Spotlight, so Siri and Spotlight can find them. Whelk never adds a transcript. Siri can use this text, and can process it on Apple's servers. Turn this off to remove every item."
      )
    }
  }

  @ViewBuilder private var appearanceSections: some View {
    Section {
      Picker("Appearance", selection: $appearance) {
        ForEach(AppearanceChoice.allCases) { option in
          Text(option.label).tag(option)
        }
      }
      Picker("Diff colors", selection: $diffPalette) {
        ForEach(DiffPalette.choices, id: \.self) { palette in
          Text(palette.label).tag(diffPaletteWire(palette: palette))
        }
      }
      .accessibilityIdentifier("diff-palette-picker")
      Picker("Units", selection: $units) {
        ForEach(UnitSystem.allCases) { option in
          Text(option.label).tag(option)
        }
      }
      .accessibilityIdentifier("units-picker")
      #if os(iOS)
        Toggle("Haptics", isOn: $hapticsEnabled)
      #else
        TextSizePicker()
      #endif
      Toggle("Read answers aloud", isOn: $readAloud)
        .accessibilityIdentifier("read-aloud-toggle")
    } header: {
      ledgerSectionHeader(
        "Appearance",
        help:
          "Appearance follows the system by default. Diff colors and the text size apply across the app."
      )
    }
    .id(LinkSettingsSection.appearance)

    AppIconSection()

    #if os(macOS)
      Section {
        Toggle("Open Quick Chat with Control-Option-Space", isOn: $quickChatHotKey)
        if quickChatHotKey && appEnvironment.quickChatShortcutTaken {
          Text(
            "Another shortcut already uses Control-Option-Space, so Quick Chat can't take it. Turn that shortcut off in System Settings, Keyboard, Keyboard Shortcuts, then turn this switch off and on."
          )
          .accessibilityIdentifier("quick-chat-shortcut-taken")
        }
        Toggle("Keep Quick Chat above other windows", isOn: $quickChatFloats)
      } header: {
        ledgerSectionHeader(
          "Quick Chat",
          help:
            "Quick Chat opens from the menu bar or the shortcut, without the main window. Pick the model, or arm it with an agent for a Work task, from its composer."
        )
      }
    #endif
  }

  private var rosterLockedNotice: String {
    if let managed = appEnvironment.managedServerListNotice {
      return managed
    }
    let policy = appEnvironment.teamPolicy
    if let who = policy.setBy, !who.isEmpty {
      return String(
        localized:
          "\(who) shared these servers and asked that they stay fixed, so they can't be changed here. This is a shared setting rather than a lock: it keeps everyone pointed at the same machines.",
        comment:
          "Shown when a shared pairing code locks the server roster. The placeholder is who shared it."
      )
    }
    return String(
      localized:
        "These servers were set by a shared pairing code, so they can't be changed here. This is a shared setting rather than a lock: it keeps everyone pointed at the same machines.",
      comment:
        "Shown when a shared pairing code locks the server roster and does not say who set it."
    )
  }

  private var privacySection: some View {
    Section {
      PrivateByWhelkBadge()
      Link("Privacy", destination: Self.privacyURL)
      if let notice = appEnvironment.retentionNotice {
        ManagedPolicyNotice(notice)
          .accessibilityIdentifier("retention-notice")
      }
    } header: {
      #if os(iOS)
        ledgerSectionHeader(
          "Privacy",
          help:
            "Screenshots and screen recordings are allowed: iOS gives an app no way to refuse them. The app covers itself in the app switcher. On Android, Whelk refuses them by default, with a switch in its Settings.",
          docs: Self.privacyURL
        )
      #else
        ledgerSectionHeader(
          "Privacy",
          help:
            "Screenshots and screen recordings are allowed: macOS gives an app no way to refuse them. On Android, Whelk refuses them by default, with a switch in its Settings.",
          docs: Self.privacyURL
        )
      #endif
    }
  }

  private var versionSection: some View {
    Section {
      LabeledContent("Version") {
        Text(Self.versionDescription)
          .ledgerData()
          .textSelection(.enabled)
      }
      .accessibilityIdentifier("settings-version")

      Button("Licenses") { showLicenses = true }
        .accessibilityIdentifier("settings-licenses")
      Link("Documentation", destination: Self.docsURL)
        .accessibilityIdentifier("settings-docs-link")
      Link("Get help", destination: Self.supportURL)
        .accessibilityIdentifier("settings-support-link")
    } header: {
      Text("About").ledgerSectionLabel()
    }
  }

  static let docsURL = URL(string: "https://getwhelk.com/docs")!
  static let privacyURL = URL(string: "https://getwhelk.com/privacy")!
  static let supportURL = URL(string: "mailto:hello@getwhelk.com")!

  static var versionDescription: String {
    let info = Bundle.main.infoDictionary
    let short = info?["CFBundleShortVersionString"] as? String ?? "?"
    let build = info?["CFBundleVersion"] as? String ?? "?"
    return "\(short) (\(build))"
  }

  private var routingRules: [PinnedRule] {
    decodeRoutingRules(json: routingRulesJSON)
  }

  #if os(iOS) || os(macOS)
    @ViewBuilder
    private var wakeSection: some View {
      Section {
        Toggle("Wake me when a session needs an answer", isOn: $wakePushEnabled)
          .accessibilityIdentifier("wake-push-toggle")
          .onChange(of: wakePushEnabled) { _, enabled in
            Task { await applyWakeSetting(enabled) }
          }
        Toggle("Show the question in the alert", isOn: $alertQuestion)
          .accessibilityIdentifier("alert-question-toggle")
      } header: {
        Text("Work Alerts").ledgerSectionLabel()
      } footer: {
        if let wakeDenialNotice {
          Text(wakeDenialNotice)
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.danger)
        }
        Text(
          "A Work session that parks on a question can tell you, naming the session and what it is asking, with its real choices answerable without unlocking. The alert is drawn on your device from the session's own record. If Whelk is not running, Apple's push service wakes it first, and that push carries nothing: no message, no session name, no server. Your device token is kept by your server. On each alert, your server passes it through Whelk's wake relay to Apple, and the relay stores nothing. Turning this off removes it from your server."
        )
      }
    }

    private func applyWakeSetting(_ enabled: Bool) async {
      wakeDenialNotice = nil
      WakePush.isEnabled = enabled
      guard enabled else {
        if let token = WakePush.lastToken, let hub = agentHubURL {
          await WakePush.send(
            token: token, to: hub, enabled: false, bearer: appEnvironment.hubBearer(forHost: hub))
        }
        return
      }
      guard await SessionAlerts.requestAuthorization() else {
        wakePushEnabled = false
        WakePush.isEnabled = false
        wakeDenialNotice = String(
          localized:
            "Whelk needs notification permission to tell you a session needs an answer. Turn it on in Settings, then try again.",
          comment: "Shown when the user declines the notification prompt for Work alerts."
        )
        return
      }
      WakePush.register()
      if let token = WakePush.lastToken, let hub = agentHubURL {
        await WakePush.send(
          token: token, to: hub, enabled: true, bearer: appEnvironment.hubBearer(forHost: hub))
      }
    }

    private var agentHubURL: URL? {
      appEnvironment.whelkServer()?.url
    }
  #endif

  @ViewBuilder private var approvalsSection: some View {
    Section {
      Picker("What needs your approval", selection: $approvalPolicy) {
        ForEach(SetupState.Approvals.allCases) { policy in
          Text(policy.label).tag(policy.rawValue)
            .disabled(!appEnvironment.allowsRung(policy.startingRung))
        }
      }
      .accessibilityIdentifier("approval-policy-picker")
    } header: {
      ledgerSectionHeader(
        "Approvals",
        help:
          "Kept on this device. A Work session starts at this level, and you can change it when you add a workspace to a conversation."
      )
    } footer: {
      if let notice = appEnvironment.autonomyNotice {
        ManagedPolicyNotice(notice)
      }
    }
  }

  private var routingHub: ServerConfig? {
    ModelRouter.serverRoute(task: .general, servers: servers).flatMap { routed in
      servers.first { $0.id == routed.serverID }
    }
  }

  @ViewBuilder private var modelRoutingSection: some View {
    Section {
      if servers.contains(where: { $0.kind == .onDevice }) {
        Picker("Where turns run", selection: $routingPreference) {
          ForEach(RoutingPreference.allCases) { option in
            Text(option.label).tag(option)
          }
        }
        .accessibilityIdentifier("routing-preference-picker")
        Text(routingPreference.detail)
          .font(WhelkFont.ui(13))
          .foregroundStyle(WhelkColor.foreground)
      }
      Toggle("Automatic model selection", isOn: $automaticRouting)
        .accessibilityIdentifier("automatic-routing-toggle")
      ForEach(RouterTask.allCases) { task in
        HStack {
          Label(task.displayName, systemImage: task.symbolName)
          Spacer()
          if let hub = routingHub {
            Text("\(hub.name) · \(serverRouteModel(task: task))")
              .foregroundStyle(WhelkColor.secondary)
              .lineLimit(1)
              .truncationMode(.middle)
              .accessibilityIdentifier("routing-\(task.id)")
          } else {
            Menu {
              Button("Last used") { setRule(nil, for: task) }
              ForEach(routingChoices) { choice in
                Button(choice.label) { setRule((choice.serverID, choice.model), for: task) }
              }
            } label: {
              Text(routingLabel(for: task))
                .foregroundStyle(WhelkColor.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
            }
            .accessibilityIdentifier("routing-\(task.id)")
          }
        }
      }
    } header: {
      if routingHub != nil {
        ledgerSectionHeader(
          "Which model answers",
          help:
            "Your Whelk Server routes each task on the server, with failover among its upstreams. With Automatic on, each message is sorted into a task here, on device, and sent to that route."
        )
      } else {
        ledgerSectionHeader(
          "Which model answers",
          help:
            "Pin the model new chats start on, per task. Unpinned tasks use your last-used model. Test a server first so its models are pinnable."
        )
      }
    }
  }

  private func modelOptions(_ server: ServerConfig) -> [String] {
    var ids = server.cachedModels.map(\.id)
    if let d = server.defaultModel, !ids.contains(d) { ids.insert(d, at: 0) }
    return ids
  }

  private struct RoutingChoice: Identifiable {
    let serverID: ServerID
    let model: String
    let label: String
    var id: String { "\(serverID.rawValue)|\(model)" }
  }

  private var routingChoices: [RoutingChoice] {
    servers.flatMap { server in
      modelOptions(server).map {
        RoutingChoice(serverID: server.id, model: $0, label: "\(server.name) · \($0)")
      }
    }
  }

  private func routingLabel(for task: RouterTask) -> String {
    guard let rule = routingRules.first(where: { $0.task == task }) else {
      return String(
        localized: "Last used",
        comment: "The routing rule of a task that has no rule: the last model used answers it.")
    }
    let serverName = servers.first { $0.id.rawValue == rule.serverId }?.name ?? rule.serverId
    return "\(serverName) · \(rule.model)"
  }

  private func setRule(_ selection: (serverID: ServerID, model: String)?, for task: RouterTask) {
    let rules =
      selection.map {
        setRoutingRule(
          rules: routingRules,
          rule: PinnedRule(task: task, serverId: $0.serverID.rawValue, model: $0.model))
      } ?? clearRoutingRule(rules: routingRules, task: task)
    routingRulesJSON = encodeRoutingRules(rules: rules)
  }

  private var hasPiServer: Bool { servers.contains { $0.kind == .pi } }

  private var chatServers: [ServerConfig] { servers.filter { $0.kind.isChatBackend } }
  private var agentServers: [ServerConfig] { servers.filter { $0.kind.isAgentBackend } }

  private var listedChatServers: [ServerConfig] {
    chatServers.filter { !$0.kind.isAgentBackend }
  }

  private var personalChatServers: [ServerConfig] {
    listedChatServers.filter { $0.sharedFrom == nil }
  }

  private var personalAgentServers: [ServerConfig] { agentServers.filter { $0.sharedFrom == nil } }

  private var personalWhelkServers: [ServerConfig] {
    personalAgentServers.filter { $0.kind == .whelkHub }
  }

  private var personalOtherAgentServers: [ServerConfig] {
    personalAgentServers.filter { $0.kind != .whelkHub }
  }

  private var personalServers: [ServerConfig] {
    personalWhelkServers + personalChatServers + personalOtherAgentServers
  }

  private var sharedServers: [ServerConfig] {
    servers.filter { $0.sharedFrom != nil }
  }

  private func sharedGroups(of servers: [ServerConfig]) -> [(team: String, servers: [ServerConfig])]
  {
    Dictionary(grouping: servers.filter { $0.sharedFrom != nil }) { $0.sharedFrom ?? "" }
      .sorted { $0.key.localizedStandardCompare($1.key) == .orderedAscending }
      .map { (team: $0.key, servers: $0.value) }
  }

  @ViewBuilder private func endpointRow(_ server: ServerConfig) -> some View {
    if server.kind == .whelkHub {
      whelkServerRow(server)
    } else {
      serverRow(server)
    }
  }

  @ViewBuilder private func serverRow(_ server: ServerConfig) -> some View {
    if appEnvironment.canEditServers {
      HStack {
        Button {
          editingServer = server
        } label: {
          serverRowLabel(server)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(.primary)
        #if os(macOS)
          Button(role: .destructive) {
            delete(server)
          } label: {
            Image(systemName: "trash")
              .foregroundStyle(WhelkColor.danger)
          }
          .buttonStyle(.borderless)
          .help("Delete this server")
          .accessibilityLabel("Delete \(server.name)")
        #endif
      }
      .swipeActions {
        Button(role: .destructive) {
          delete(server)
        } label: {
          Label("Delete", systemImage: "trash")
        }
      }
      .contextMenu {
        Button(role: .destructive) {
          delete(server)
        } label: {
          Label("Delete", systemImage: "trash")
        }
      }
    } else {
      serverRowLabel(server)
    }
  }

  @ViewBuilder private func whelkServerRow(_ server: ServerConfig) -> some View {
    if appEnvironment.canEditServers {
      Button {
        editingServer = server
      } label: {
        whelkServerRowLabel(server)
          .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .foregroundStyle(.primary)
      .accessibilityIdentifier("whelk-server-row")
      .swipeActions {
        Button(role: .destructive) {
          delete(server)
        } label: {
          Label("Delete", systemImage: "trash")
        }
      }
      .contextMenu {
        Button(role: .destructive) {
          delete(server)
        } label: {
          Label("Delete", systemImage: "trash")
        }
      }
    } else {
      whelkServerRowLabel(server)
    }
  }

  private func healthBadge(for server: ServerConfig) -> Text? {
    guard let state = appEnvironment.chatReadiness[server.id]?.state else { return nil }
    let label: LocalizedStringKey? =
      switch state {
      case .usable: "Ready"
      case .unauthenticated: "Sign-in needed"
      case .noModel: "No model"
      case .unreadable: "No reply"
      case .unreachable: "Offline"
      @unknown default: nil
      }
    return label.map { Text($0) }
  }

  @ViewBuilder private func healthBadgeView(for server: ServerConfig) -> some View {
    if let badge = healthBadge(for: server) {
      badge
        .ledgerData()
        .foregroundStyle(WhelkColor.secondary)
        .accessibilityIdentifier("server-health-badge")
    }
  }

  @ViewBuilder private func whelkServerRowLabel(_ server: ServerConfig) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack {
        Text(server.name)
        Spacer()
        healthBadgeView(for: server)
        Text(whelkServerState(server)).ledgerData()
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityIdentifier("whelk-server-state")
      }
      Text(server.baseURL.absoluteString).ledgerData()
      ServerExposureNotice(urlText: server.baseURL.absoluteString)
      if let workspace = server.workspace, !workspace.isEmpty {
        Text("Workspace: \(workspace)").ledgerData()
          .lineLimit(1)
          .truncationMode(.middle)
      }
      if let model = server.defaultModel, !model.isEmpty {
        Text("Default model: \(model)").ledgerData()
          .lineLimit(1)
          .truncationMode(.middle)
      }
    }
  }

  private func whelkServerState(_ server: ServerConfig) -> String {
    let count = server.cachedModels.count
    if count == 0 {
      return String(
        localized: "Not tested yet", comment: "A Whelk Server row that has not loaded its models.")
    }
    return String(
      localized: "\(count) models loaded",
      comment:
        "A Whelk Server row: how many models the last test found. The placeholder is the count."
    )
  }

  @ViewBuilder private func serverRowLabel(_ server: ServerConfig) -> some View {
    VStack(alignment: .leading, spacing: 2) {
      HStack {
        Text(server.name)
        Spacer()
        healthBadgeView(for: server)
      }
      Text(server.baseURL.absoluteString)
        .ledgerData()
        .foregroundStyle(WhelkColor.secondary)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func delete(_ server: ServerConfig) {
    guard appEnvironment.canEditServers else { return }
    try? appEnvironment.servers.delete(id: server.id)
    guard server.kind == .pi,
      let connection = PiConnection(urlString: server.baseURL.absoluteString)
    else { return }
    let secret = PiHostSecret()
    try? secret.setPrivateKeyPEM(nil, for: connection)
    try? secret.setPassphrase(nil, for: connection)
    try? secret.setHostKeyFingerprint(nil, for: connection)
    if PiConnection(urlString: piHostURL) == connection { piHostURL = "" }
  }

}

#if os(macOS)
  private struct TextSizePicker: View {
    @Bindable private var scale = TextScale.shared

    var body: some View {
      Picker("Text size", selection: $scale.factor) {
        ForEach(TextScale.steps, id: \.self) { step in
          Text(step, format: .percent).tag(step)
        }
      }
      .accessibilityIdentifier("text-size-picker")
    }
  }
#endif
