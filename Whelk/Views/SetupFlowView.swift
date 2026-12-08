import SwiftUI
import WhelkKit

struct SetupFlowView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @State private var state: SetupState
  @AppStorage(SettingsKeys.completedSetupFlow) private var completed = false
  @State private var saveFailure: String?
  @State private var hubTest: HubTest?
  @State private var hubTestGeneration = 0
  @State private var agentURLText = ""
  @State private var showManualAgent = false
  @AppStorage(SettingsKeys.agentServerURL) private var agentServerURL = ""
  @Environment(\.dynamicTypeSize) private var typeSize
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
  #endif

  private enum HubTest: Equatable {
    case testing
    case reached(String)
    case failed(String)
  }

  init(startingAt step: Int = 0) {
    let state = SetupState(onDeviceAvailable: Self.onDeviceAvailableForSetup)
    state.step = setupStepFromNumber(number: UInt32(max(0, step)) + 1)
    _state = State(initialValue: state)
  }

  // The simulator has no Apple Intelligence, so a UI test cannot see the
  // pre-armed default. A DEBUG-only launch argument forces it, so the test can
  // prove the first chat needs no tap.
  private static var onDeviceAvailableForSetup: Bool {
    #if DEBUG
      let arguments = ProcessInfo.processInfo.arguments
      if arguments.contains("-whelk-force-on-device-setup") {
        return true
      }
      if arguments.contains("-whelk-force-off-device-setup") {
        return false
      }
    #endif
    return OnDeviceModel.isAvailable
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      if !typeSize.isAccessibilitySize {
        header
          .padding(20)
        Divider().overlay(WhelkColor.hairline)
      }
      stepBody
      Divider().overlay(WhelkColor.hairline)
      footer
    }
    .background(WhelkColor.background)
    #if os(macOS)
      .frame(minWidth: 560, idealWidth: 640, minHeight: 520, idealHeight: 620)
    #endif
  }

  @ViewBuilder private var stepBody: some View {
    if fitsWithoutScroll {
      GeometryReader { proxy in
        ViewThatFits(in: .vertical) {
          welcomeColumn(tuckHeight: 160)
          welcomeColumn(tuckHeight: 116)
          welcomeColumn(tuckHeight: 72)
          ScrollView { welcomeColumn(tuckHeight: 160) }
        }
        .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
      }
    } else {
      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          if typeSize.isAccessibilitySize {
            header
          }
          currentStep
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
  }

  private func welcomeColumn(tuckHeight: CGFloat) -> some View {
    welcomeStep(tuckHeight: tuckHeight)
      .padding(20)
      .frame(maxWidth: .infinity, alignment: .leading)
  }

  // The welcome step holds the one flexible element, the Tuck illustration, so
  // it fits a phone with no scroll: the illustration takes the largest size that
  // leaves room for the full text and the Continue control. The answer form and
  // the review can exceed a phone, so they keep a scroll. A larger screen keeps
  // the scroll too, because its window can be short.
  private var fitsWithoutScroll: Bool {
    guard state.step == SetupState.welcomeStep, !typeSize.isAccessibilitySize else { return false }
    #if os(iOS)
      return sizeClass == .compact
    #else
      return false
    #endif
  }

  private var stepNumber: Int { Int(setupStepNumber(step: state.step)) }

  private var header: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        Text(
          "Step \(String(format: "%02d", stepNumber)) / \(String(format: "%02d", SetupState.stepCount))"
        )
        .ledgerData(11)
        Spacer()
      }
      HStack(spacing: 4) {
        ForEach(0..<SetupState.stepCount, id: \.self) { index in
          Rectangle()
            .fill(index < stepNumber ? WhelkColor.foreground : WhelkColor.hairline)
            .frame(height: 2)
        }
      }
      .accessibilityElement()
      .accessibilityLabel("Step \(stepNumber) of \(SetupState.stepCount)")
      Text(stepTitle)
        .font(WhelkFont.ui(20).weight(.medium))
        .foregroundStyle(WhelkColor.foreground)
        .fixedSize(horizontal: false, vertical: true)
    }
  }

  private var reviewRowLayout: AnyLayout {
    typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
      : AnyLayout(HStackLayout(alignment: .top, spacing: 14))
  }

  private var footerLayout: AnyLayout {
    typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12)) : AnyLayout(HStackLayout())
  }

  private var footer: some View {
    footerLayout {
      if !state.isFirstStep {
        Button("Back") { state.retreat() }
          .buttonStyle(.plain)
          .foregroundStyle(WhelkColor.accent)
      }
      if !typeSize.isAccessibilitySize {
        Spacer()
      }
      Button(state.isLastStep || state.finishesFromAnswerStep ? "Open Whelk" : "Continue") {
        if state.isLastStep || state.finishesFromAnswerStep { finish() } else { state.advance() }
      }
      .ledgerProminentButton()
      .disabled(!state.canAdvance)
    }
    .padding(20)
    .frame(minHeight: 44)
  }

  private var stepTitle: LocalizedStringKey {
    switch state.step {
    case SetupState.welcomeStep: "Your private AI"
    case SetupState.answerStep: "Choose how Whelk answers"
    default: "Start your first conversation"
    }
  }

  @ViewBuilder private var currentStep: some View {
    switch state.step {
    case SetupState.welcomeStep: welcomeStep(tuckHeight: 160)
    case SetupState.answerStep: answerStep
    default: reviewStep
    }
  }

  private func welcomeStep(tuckHeight: CGFloat) -> some View {
    VStack(alignment: .leading, spacing: 18) {
      TuckFigure(height: tuckHeight)
        .frame(maxWidth: .infinity)
        .padding(.bottom, 2)

      Text("Your AI, on your machines, in your record.")
        .font(WhelkFont.display(26))
        .foregroundStyle(WhelkColor.foreground)
        .fixedSize(horizontal: false, vertical: true)

      Text(
        "Ask anything, drive real work, keep every word of it. Whelk talks to the models you choose, and the record stays on this device unless you turn on sync."
      )
      .foregroundStyle(WhelkColor.foreground)
      .fixedSize(horizontal: false, vertical: true)

      Rectangle()
        .fill(WhelkColor.hairline)
        .frame(height: 1)

      VStack(alignment: .leading, spacing: 12) {
        setupPromise(
          "Answer with a model you run",
          "On this device, a local runtime, or a badged cloud key. No server is required.")
        setupPromise(
          "Add a server when you want",
          "A Whelk Server brings your agents and connectors. It is a choice, never a gate.")
        setupPromise(
          "Your record stays here", "On this device, until you turn on sync.")
      }

      Text(
        "No account at any step. Nothing leaves this device until you test a server you named."
      )
      .foregroundStyle(WhelkColor.foreground)
      .fixedSize(horizontal: false, vertical: true)
    }
  }

  private func setupPromise(_ title: LocalizedStringKey, _ detail: LocalizedStringKey) -> some View
  {
    VStack(alignment: .leading, spacing: 3) {
      Text(title)
        .fontWeight(.semibold)
        .foregroundStyle(WhelkColor.foreground)
        .fixedSize(horizontal: false, vertical: true)
      Text(detail)
        .foregroundStyle(WhelkColor.foreground)
        .fixedSize(horizontal: false, vertical: true)
    }
  }

  private var answerStep: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text(
        "Pick how Whelk answers. No server is required. You can add one any time in Settings."
      )
      .foregroundStyle(WhelkColor.foreground)

      serverSection

      otherWaysSection

      fallbackConfig

      Link("How do I find my address?", destination: SettingsView.docsURL)
        .font(WhelkFont.ui(13))
        .foregroundStyle(WhelkColor.accent)
        .frame(minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityIdentifier("setup-docs-link")
    }
  }

  private func noServerID(_ option: SetupState.Hub) -> String {
    switch option {
    case .onDevice: "setup-on-device-choice"
    case .cloudKey: "setup-cloud-key-choice"
    default: "setup-provider-direct-choice"
    }
  }

  @ViewBuilder private var fallbackConfig: some View {
    if state.hub == .providerDirect {
      addressBlock
    }

    if state.hub == .cloudKey {
      SecureField("Your Anthropic API key", text: $state.hubToken)
        .textFieldStyle(.plain)
        .font(WhelkFont.data(13))
        .padding(12)
        .ledgerCard()
        .accessibilityLabel("Anthropic API key")
        .accessibilityIdentifier("setup-cloud-key-field")
      Text(
        "Whelk sends your prompts to Anthropic when you use this key. No Whelk service is in the path. Switch to a local model or your own server any time in Settings."
      )
      .font(WhelkFont.ui(12))
      .foregroundStyle(WhelkColor.foreground)
    }
  }

  @ViewBuilder private var addressBlock: some View {
    TextField(addressPlaceholder, text: $state.hubAddress)
      .urlKeyboard()
      .noAutocapitalization()
      .autocorrectionDisabled()
      .textFieldStyle(.plain)
      .font(WhelkFont.data(13))
      .padding(12)
      .ledgerCard()
      .accessibilityLabel(addressLabel)
      .accessibilityIdentifier("setup-address-field")
      .onChange(of: state.hubAddress) {
        hubTest = nil
        hubTestGeneration += 1
      }

    ServerExposureNotice(urlText: state.hubAddress)

    ProviderScanRow(identifier: "setup-scan") { endpoint in
      state.hubAddress = endpoint.url.absoluteString
      hubTest = nil
      hubTestGeneration += 1
    }

    HStack(spacing: 10) {
      Button("Test") { testHub() }
        .buttonStyle(.plain)
        .foregroundStyle(WhelkColor.accent)
        .disabled(hubTest == .testing)
        .accessibilityIdentifier("setup-test-hub")

      switch hubTest {
      case .testing:
        Text("Testing").font(WhelkFont.ui(13)).foregroundStyle(WhelkColor.secondary)
      case .reached(let what), .failed(let what):
        Text(what)
          .font(WhelkFont.ui(13))
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("setup-test-result")
      case nil:
        EmptyView()
      }
      Spacer(minLength: 0)
    }
  }

  private var serverSection: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("Whelk Server").ledgerSectionLabel()
      Text(
        "One address answers for every model, agent and connector you run. It is the recommended path."
      )
      .font(WhelkFont.ui(13))
      .foregroundStyle(WhelkColor.foreground)

      Button {
        appEnvironment.openPairing(blob: "")
      } label: {
        SwiftUI.Label("Scan or paste a code", systemImage: "qrcode.viewfinder")
          .font(WhelkFont.ui(14))
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(12)
          .ledgerCard()
      }
      .buttonStyle(.plain)
      .accessibilityIdentifier("setup-pair-button")

      Text(
        "One door for a device you own and for an invite to another device. Scan the code, paste it, or find a server on your network and type its address."
      )
      .font(WhelkFont.ui(12))
      .foregroundStyle(WhelkColor.foreground)
    }
  }

  private var otherWaysSection: some View {
    VStack(alignment: .leading, spacing: 10) {
      Divider().overlay(WhelkColor.hairline).padding(.top, 6)
      Text("Other ways to answer").ledgerSectionLabel()

      ForEach(SetupState.Hub.fallbacks(onDeviceAvailable: OnDeviceModel.isAvailable), id: \.self) {
        option in
        choice(
          selected: state.hub == option,
          title: hubTitle(option),
          detail: hubDetail(option),
          marker: nil,
          identifier: noServerID(option)
        ) {
          state.hub = option
          hubTest = nil
          hubTestGeneration += 1
        }
      }

      if case .recoverable(let reason) = OnDeviceModel.presence {
        onDeviceNotReadyRow(reason: reason)
      }

      DisclosureGroup("Enter an agent address (opencode)", isExpanded: $showManualAgent) {
        VStack(alignment: .leading, spacing: 8) {
          TextField("http://mac-studio.local:4096", text: $agentURLText)
            .urlKeyboard()
            .noAutocapitalization()
            .autocorrectionDisabled()
            .submitLabel(.go)
            .onSubmit(saveAgentServer)
            .textFieldStyle(.plain)
            .font(WhelkFont.data(13))
            .padding(12)
            .ledgerCard()
            .accessibilityLabel("Agent server URL")
            .accessibilityIdentifier("setup-agent-url-field")
          ServerExposureNotice(urlText: agentURLText)
          Button("Add agent", action: saveAgentServer)
            .ledgerProminentButton()
            .disabled(URL(userEntered: agentURLText) == nil)
            .accessibilityIdentifier("setup-agent-url-add")
        }
        .padding(.top, 4)
      }
      .font(WhelkFont.ui(13))
      .tint(WhelkColor.secondary)
    }
  }

  private func saveAgentServer() {
    guard let url = URL(userEntered: agentURLText) else { return }
    agentServerURL = url.absoluteString
    appEnvironment.saveAgentServer(kind: .opencode, url: url)
  }

  private var addressPlaceholder: String {
    state.hub == .some(.providerDirect) ? "localhost:1234" : "mac-studio.local:41235"
  }

  private var addressLabel: String {
    state.hub == .some(.providerDirect)
      ? String(
        localized: "Server address",
        comment: "Accessibility label of the setup address field for a model server.")
      : String(
        localized: "Whelk Server address",
        comment: "Accessibility label of the setup address field for a Whelk Server.")
  }

  private func hubTitle(_ option: SetupState.Hub) -> String {
    switch option {
    case .onDevice:
      String(
        localized: "Use the model on this device",
        comment: "Server choice: answer here, with no server at all."
      )
    case .providerDirect:
      String(
        localized: "Use a model server or provider directly",
        comment: "Server choice: no server, an address added afterwards."
      )
    case .thisMachine:
      String(
        localized: "Use a Whelk Server running on this machine",
        comment: "Server choice: a Whelk Server on this machine."
      )
    case .discovered:
      String(
        localized: "Use a Whelk Server on your network",
        comment: "Server choice: a Whelk Server found nearby.")
    case .manual:
      String(
        localized: "Enter a Whelk Server address",
        comment: "Server choice: type a Whelk Server address.")
    case .cloudKey:
      String(
        localized: "Use a cloud model with your own key",
        comment: "Server choice: a badged cloud provider reached with a key.")
    }
  }

  private func hubDetail(_ option: SetupState.Hub) -> String {
    switch option {
    case .onDevice:
      String(
        localized: "Answers offline. Short turns only, and you can add a server later.",
        comment: "Server choice detail: the fallback for somebody with no server."
      )
    case .providerDirect:
      String(
        localized:
          "LM Studio, Ollama, mlx-lm, vLLM or llama.cpp. Add a cloud key later, in Settings.",
        comment: "Server choice detail: the direct path, with no server in it."
      )
    case .thisMachine:
      String(
        localized: "It has to be installed and running already.",
        comment: "Server choice detail: the app does not install or start a server."
      )
    case .discovered:
      String(
        localized: "One on your network, reached at an address you know.",
        comment: "Server choice detail: a server on the local network."
      )
    case .manual:
      String(
        localized: "For a server reached over a VPN or by name.",
        comment: "Server choice detail: an address typed in."
      )
    case .cloudKey:
      String(
        localized: "Anthropic (Claude). Your prompts go to Anthropic, badged on each turn.",
        comment: "Server choice detail: a badged cloud exit with a key."
      )
    }
  }

  private var reviewStep: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("This is how Whelk will answer. Open a chat and ask.")
        .foregroundStyle(WhelkColor.foreground)

      VStack(spacing: 0) {
        ForEach(Array(state.summary.enumerated()), id: \.offset) { index, row in
          reviewRowLayout {
            Text(row.term)
              .ledgerSectionLabel()
              .frame(width: typeSize.isAccessibilitySize ? nil : 120, alignment: .leading)
            Text(row.detail)
              .foregroundStyle(WhelkColor.foreground)
            if !typeSize.isAccessibilitySize {
              Spacer(minLength: 8)
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.vertical, 10)
          if index < state.summary.count - 1 {
            Divider().overlay(WhelkColor.hairline)
          }
        }
      }
      .padding(.horizontal, 14)
      .ledgerCard()

      Text(
        "Approvals, the default model and routing use the recommended defaults. Change them any time in Settings."
      )
      .font(WhelkFont.ui(13))
      .foregroundStyle(WhelkColor.foreground)

      if let saveFailure {
        Text(saveFailure)
          .font(WhelkFont.ui(13))
          .foregroundStyle(WhelkColor.danger)
      }

      if state.savesHubRow && state.credential == nil {
        Text("Pair the server in Settings to authorize this device.")
          .font(WhelkFont.ui(13))
          .foregroundStyle(WhelkColor.foreground)
      }
    }
  }

  private func choice(
    selected: Bool, title: String, detail: String, marker: String?,
    identifier: String? = nil, act: @escaping () -> Void
  ) -> some View {
    Button(action: act) {
      HStack(alignment: .top, spacing: 12) {
        Rectangle()
          .fill(selected ? WhelkColor.accent : Color.clear)
          .frame(width: 2)
        VStack(alignment: .leading, spacing: 3) {
          Text(title).foregroundStyle(WhelkColor.foreground)
          Text(detail)
            .font(WhelkFont.ui(13))
            .foregroundStyle(WhelkColor.foreground)
          if let marker, typeSize.isAccessibilitySize {
            choiceMarker(marker)
          }
        }
        Spacer(minLength: 8)
        if let marker, !typeSize.isAccessibilitySize {
          choiceMarker(marker)
        }
      }
      .padding(.vertical, 12)
      .padding(.trailing, 14)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(selected ? WhelkColor.background : WhelkColor.surface)
      .overlay(Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(selected ? [.isSelected] : [])
    .accessibilityIdentifier(identifier ?? "")
  }

  private func onDeviceNotReadyRow(reason: String) -> some View {
    VStack(alignment: .leading, spacing: 3) {
      Text(hubTitle(.onDevice)).foregroundStyle(WhelkColor.foreground)
      Text(reason)
        .font(WhelkFont.ui(13))
        .foregroundStyle(WhelkColor.foreground)
        .fixedSize(horizontal: false, vertical: true)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.vertical, 12)
    .padding(.horizontal, 14)
    .background(WhelkColor.surface)
    .overlay(Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("setup-on-device-not-ready")
  }

  private func choiceMarker(_ marker: String) -> some View {
    Text(marker)
      .font(WhelkFont.data(9))
      .textCase(.uppercase)
      .tracking(1.3)
      .foregroundStyle(WhelkColor.sealText)
      .padding(.horizontal, 6)
      .padding(.vertical, 3)
      .background(WhelkColor.seal)
  }

  private func testHub() {
    guard let written = state.writtenServer else {
      hubTest = .failed(
        state.hubAddress.trimmingCharacters(in: .whitespaces).isEmpty
          ? String(
            localized: "Enter the address first, like http://mac-studio.local:41235.",
            comment: "Setup flow: Test was used with no address typed."
          )
          : String(
            localized:
              "That address can't be read. It needs a host and a port, like http://mac-studio.local:41235.",
            comment: "Setup flow: Test was used with an address that does not parse."
          )
      )
      return
    }
    hubTest = .testing
    hubTestGeneration += 1
    let generation = hubTestGeneration
    Task {
      let result: HubTest
      do {
        result = .reached(
          try await reach(written.url, kind: written.kind, credential: state.credential))
      } catch let error as AdapterError {
        result = .failed(error.userMessage)
      } catch {
        result = .failed(
          String(
            localized: "No answer. Check the address and that the server is running.",
            comment: "Setup flow: the address did not answer a connection test."
          ))
      }
      guard hubTestGeneration == generation else { return }
      hubTest = result
    }
  }

  private func reach(_ url: URL, kind: ServerKind, credential: String?) async throws -> String {
    switch kind {
    case .whelkHub:
      let handshake = try await WhelkHubAdapter.verify(baseURL: url, token: credential)
      let reached = String(
        localized: "Reached \(handshake.name) \(handshake.version)",
        comment: "Setup flow: the server answered and said what it is."
      )
      // The server is up; whether it can answer a chat is a second question,
      // and a server with no upstreams answers it with the sentence that names
      // the fix. That sentence belongs here, not on the first message.
      do {
        let count = try await OpenAICompatAdapter(
          baseURL: url, apiKey: credential, dialect: .generic, wire: RustChatWire()
        ).models().count
        guard count > 0 else { return reached }
        return String(
          localized: "Reached \(handshake.name) \(handshake.version). \(count) models.",
          comment: "Setup flow: the server answered, said what it is, and listed its models."
        )
      } catch let error as AdapterError {
        return String(
          localized: "\(reached). It cannot list models yet: \(error.userMessage)",
          comment:
            "Setup flow: the server answered but refused to list models; the second sentence is the server's own."
        )
      }
    default:
      let models = try await OpenAICompatAdapter(baseURL: url, wire: RustChatWire()).models()
      return String(
        localized: "Reached the server. \(models.count) models.",
        comment: "Setup flow: a model server answered with its list."
      )
    }
  }

  private func finish() {
    if state.hub == .onDevice {
      do {
        try appEnvironment.addOnDeviceModel()
      } catch {
        saveFailure = String(
          localized: "The on-device model was not added: \(error.localizedDescription)",
          comment: "Shown on the review step when the roster refused the on-device row."
        )
        return
      }
    }

    for written in state.writtenServers {
      if !appEnvironment.allowsEndpoint(kind: written.kind, url: written.url) {
        saveFailure = appEnvironment.cloudOffNotice
        return
      }
      do {
        var row = ServerConfig(
          name: written.name,
          baseURL: written.url,
          kind: written.kind,
          dialect: written.dialect
        )
        row.workspace = written.workspace
        // The chosen default is written by name on a Whelk Server: its routes
        // are model ids. The first listed model is only ever a fallback.
        if written.kind == .whelkHub {
          row.defaultModel = state.defaultModelID
        }
        try appEnvironment.servers.save(row, apiKey: .some(written.apiKey))
        let catalog = appEnvironment.catalog
        let store = appEnvironment.servers
        Task {
          guard let models = try? await catalog.models(for: row, refresh: true),
            let first = models.first,
            var saved = try? store.server(id: row.id),
            saved.defaultModel == nil
          else { return }
          saved.defaultModel = first.id
          try? store.save(saved)
        }
      } catch {
        saveFailure = String(
          localized: "\(written.name) was not saved: \(error.localizedDescription)",
          comment: "Shown on the review step when the roster refused the row."
        )
        return
      }
    }

    UserDefaults.standard.set(
      state.routing == .classifyOnDevice, forKey: SettingsKeys.automaticRouting)
    if let approvals = state.approvals {
      UserDefaults.standard.set(approvals.stored, forKey: SettingsKeys.approvalPolicy)
    }

    completed = true
    dismiss()
  }
}

private struct ProviderScanRow: View {
  let identifier: String
  let onPick: (DiscoveredEndpoint) -> Void

  @State private var scanning = false
  @State private var scanned: [DiscoveredEndpoint] = []
  @State private var didScan = false

  var body: some View {
    Button(action: scan) {
      HStack(spacing: 8) {
        if scanning {
          ProgressView()
          Text("Scanning…")
        } else {
          Label("Scan for local servers", systemImage: "wifi")
        }
      }
      .font(WhelkFont.ui(13))
      .foregroundStyle(WhelkColor.accent)
    }
    .buttonStyle(.plain)
    .disabled(scanning)
    .accessibilityIdentifier(identifier)

    ForEach(scanned, id: \.url) { endpoint in
      Button {
        onPick(endpoint)
      } label: {
        VStack(alignment: .leading, spacing: 2) {
          Text(endpoint.name).font(WhelkFont.ui(13))
          Text(endpoint.url.absoluteString).ledgerData()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .ledgerCard()
      }
      .buttonStyle(.plain)
    }

    if didScan, scanned.isEmpty, !scanning {
      Text("No server answered. Type an address above, or start your server and scan again.")
        .font(WhelkFont.ui(12))
        .foregroundStyle(WhelkColor.foreground)
    }
  }

  private func scan() {
    scanning = true
    didScan = false
    scanned = []
    Task {
      var found: [DiscoveredEndpoint] = []
      for await endpoint in LocalhostEndpointDiscovery().discover() {
        found.append(endpoint)
      }
      scanned = found.whelkServerFirst()
      scanning = false
      didScan = true
    }
  }
}
