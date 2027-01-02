import SwiftUI
import WhelkKit

#if os(iOS) || os(macOS)
  import UserNotifications
#endif

#if os(macOS)
  import AppKit
#endif

@main
struct WhelkApp: App {
  @State private var appEnvironment = AppEnvironment(
    inMemory: Self.prepareLaunch(), seed: Self.seededServer)
  #if os(iOS)
    @UIApplicationDelegateAdaptor(PushDelegate.self) private var pushDelegate
  #elseif os(macOS)
    @NSApplicationDelegateAdaptor(PushDelegate.self) private var pushDelegate
  #endif

  init() {
    TranscriptExportFile.clear()
    #if DEBUG
      print("whelk-core \(whelkCoreVersion())")
    #endif
  }

  private static var isSetupPreviewLaunch: Bool {
    #if DEBUG
      let args = ProcessInfo.processInfo.arguments
      return args.contains("-whelk-setup-preview") && args.contains("-whelk-reset")
    #else
      false
    #endif
  }

  private static var isAgentsPreviewLaunch: Bool {
    #if DEBUG
      let args = ProcessInfo.processInfo.arguments
      return args.contains("-whelk-agents-preview") && args.contains("-whelk-reset")
    #else
      false
    #endif
  }

  private static var setupPreviewStep: Int {
    #if DEBUG
      let args = ProcessInfo.processInfo.arguments
      guard let at = args.firstIndex(of: "-whelk-setup-preview"),
        args.index(after: at) < args.endIndex,
        let value = Int(args[args.index(after: at)])
      else { return 0 }
      return value
    #else
      0
    #endif
  }

  private static var isResetLaunch: Bool {
    ProcessInfo.processInfo.arguments.contains("-whelk-reset")
  }

  #if DEBUG && os(macOS)
    private static var debugWindowSize: CGSize? {
      let args = ProcessInfo.processInfo.arguments
      guard let at = args.firstIndex(of: "-whelk-window-size"),
        args.index(after: at) < args.endIndex
      else { return nil }
      let parts = args[args.index(after: at)].split(separator: "x")
      guard parts.count == 2, let width = Double(parts[0]), let height = Double(parts[1]),
        width > 0, height > 0
      else { return nil }
      return CGSize(width: width, height: height)
    }
  #endif

  #if os(macOS)
    private static func applyDebugWindowSize() {
      #if DEBUG
        guard let size = debugWindowSize else { return }
        DispatchQueue.main.async {
          MainActor.assumeIsolated {
            let windows = NSApp.windows
            guard
              let window = windows.first(where: {
                $0.identifier?.rawValue.contains(mainWindowID) == true
              }) ?? windows.first(where: { $0.isVisible && !($0 is NSPanel) })
            else { return }
            window.setContentSize(size)
            window.center()
          }
        }
      #endif
    }
  #endif

  static var seededServer: AppEnvironment.SeededServer? {
    #if DEBUG
      guard let raw = seedValue(for: "-whelk-seed-server"),
        let url = URL(userEntered: raw),
        let model = seedValue(for: "-whelk-seed-model"), !model.isEmpty
      else { return nil }
      return AppEnvironment.SeededServer(
        url: url, model: model,
        longConversation: seedValue(for: "-whelk-seed-long-conversation").flatMap { Int($0) })
    #else
      return nil
    #endif
  }

  #if DEBUG
    private static func seedValue(for flag: String) -> String? {
      guard isResetLaunch else { return nil }
      let arguments = ProcessInfo.processInfo.arguments
      guard let at = arguments.firstIndex(of: flag) else { return nil }
      let value = arguments.index(after: at)
      guard value < arguments.endIndex else { return nil }
      return arguments[value]
    }
  #endif

  @discardableResult
  private static func prepareLaunch() -> Bool {
    guard isResetLaunch else { return false }
    for key in SettingsKeys.all {
      UserDefaults.standard.removeObject(forKey: key)
    }
    let policies = TeamPolicyStore()
    policies.setPolicyJSON(nil)
    policies.clearManagedEnvelope()
    #if DEBUG
      print("whelk: reset launch")
    #endif
    return true
  }
  @AppStorage(SettingsKeys.appearance) private var appearance: AppearanceChoice = .system
  @Environment(\.scenePhase) private var scenePhase

  #if os(macOS)
    @State private var services: ServicesProvider?
    @State private var menuBar: MenuBarPanelController?
  #endif

  static let mainWindowID = "whelk-main"

  var body: some Scene {
    WindowGroup(id: Self.mainWindowID) {
      RecordGate {
        if let failure = appEnvironment.databaseFailure {
          DatabaseRecoveryView(
            failure: failure,
            retry: { Task { await appEnvironment.reopenRecord() } },
            reset: {
              AppEnvironment.discardRecord()
              Task { await appEnvironment.reopenRecord() }
            }
          )
        } else if Self.isSetupPreviewLaunch {
          SetupFlowView(startingAt: Self.setupPreviewStep)
        } else if Self.isAgentsPreviewLaunch {
          NavigationStack { AgentListView() }
        } else {
          RootView()
        }
      }
      .environment(appEnvironment)
      .modifier(WhelkBodyFont())
      .toggleStyle(.ledger)
      .privacySensitive()
      #if os(iOS)
        .overlay {
          if scenePhase != .active {
            SnapshotCover()
          }
        }
      #endif
      #if os(macOS)
        .onChange(of: appearance, initial: true) { _, appearance in
          appearance.applyToApp()
          Self.applyDebugWindowSize()
        }
      #else
        .preferredColorScheme(appearance.colorScheme)
      #endif
      .onOpenURL { url in
        Task {
          await appEnvironment.recordOpened()
          handleOpenURL(url)
        }
      }
      .task {
        await appEnvironment.recordOpened()
        await appEnvironment.renewSeatIfHeld()
      }
      .task { SeatStore.purgeLegacyLicense() }
      .onChange(of: scenePhase) { _, phase in
        if phase == .active {
          Task {
            await appEnvironment.recordOpened()
            await appEnvironment.renewSeatIfHeld()
            await appEnvironment.refreshManagedPolicy()
          }
        }
      }
      #if os(iOS)
        .task { await ArmedSessionLiveActivity.endOrphaned() }
      #endif
      #if os(iOS) || os(macOS)
        .task {
          await appEnvironment.recordOpened()
          PushDelegate.environment = appEnvironment
          SessionAlerts.repostSource = appEnvironment
        }
      #endif
      #if os(macOS)
        .task {
          await appEnvironment.recordOpened()
          guard services == nil else { return }
          let provider = ServicesProvider(environment: appEnvironment)
          provider.register()
          services = provider
        }
        .task {
          await appEnvironment.recordOpened()
          guard menuBar == nil else { return }
          let controller = MenuBarPanelController(environment: appEnvironment)
          controller.install()
          menuBar = controller
        }
        .frame(minWidth: 720, minHeight: 480)
      #endif
    }
    #if os(macOS)
      .defaultSize(width: 1040, height: 720)
      .commands {
        CommandGroup(replacing: .newItem) {
          Button("New Chat") { appEnvironment.requestNewChat() }
          .keyboardShortcut("n", modifiers: .command)
          Button("Add a Workspace…") { appEnvironment.requestNewWorkSession() }
          .keyboardShortcut("n", modifiers: [.command, .shift])
          NewWindowButton()
          Button("Open Last Chat Beside") { appEnvironment.requestOpenBeside() }
          .keyboardShortcut("o", modifiers: [.command, .shift])
        }
        CommandGroup(before: .toolbar) {
          TextSizeCommands()
        }
      }
    #endif

    #if os(macOS)
      Settings {
        RecordGate { SettingsView() }
          .environment(appEnvironment)
          .modifier(WhelkBodyFont())
          .toggleStyle(.ledger)
      }

    #endif
  }

  private func openSharedDrop(id: String) {
    Task.detached(priority: .userInitiated) {
      guard let drop = SharedInbox.take(id: id) else { return }
      let attachments = drop.files.compactMap { file, data -> MessageAttachment? in
        guard let kind = MessageAttachment.Kind(rawValue: file.kind) else { return nil }
        return MessageAttachment(
          kind: kind, mimeType: file.mimeType, filename: file.filename, data: data
        )
      }
      guard !attachments.isEmpty || (drop.text?.isEmpty == false) else { return }
      let text = drop.text ?? ""
      await MainActor.run {
        appEnvironment.openSharedText(text, attachments: attachments)
      }
    }
  }

  private func handleOpenURL(_ url: URL) {
    guard url.scheme == "whelk" else { return }
    switch url.host {
    case "share":
      let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
      if let id = query?.first(where: { $0.name == "inbox" })?.value {
        openSharedDrop(id: id)
        return
      }
      if let text = query?.first(where: { $0.name == "text" })?.value, !text.isEmpty {
        appEnvironment.openSharedText(text)
      }
    case "pair":
      guard decodePairingCode(raw: url.absoluteString).code != nil else { return }
      appEnvironment.openPairing(blob: url.absoluteString)
    case "seat":
      guard let invite = decodeSeatInvite(text: url.absoluteString) else { return }
      appEnvironment.openSeatInvite(invite)
    case "watch":
      guard let link = decodeWatchLink(text: url.absoluteString) else { return }
      appEnvironment.openWatchLink(link)
    default:
      guard let link = parseWhelkLink(url: url.absoluteString) else { return }
      appEnvironment.open(link)
    }
  }
}

#if os(macOS)
  private struct TextSizeCommands: View {
    private let scale = TextScale.shared

    var body: some View {
      Button("Make Text Bigger") { scale.enlarge() }
        .keyboardShortcut("+", modifiers: .command)
        .disabled(!scale.canEnlarge)
      Button("Make Text Smaller") { scale.reduce() }
        .keyboardShortcut("-", modifiers: .command)
        .disabled(!scale.canReduce)
      Button("Make Text Normal Size") { scale.reset() }
        .keyboardShortcut("0", modifiers: .command)
        .disabled(scale.isActualSize)
      Divider()
    }
  }

  private struct NewWindowButton: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
      Button("New Window") {
        openWindow(id: WhelkApp.mainWindowID)
      }
      .keyboardShortcut("n", modifiers: [.command, .option])
    }
  }
#endif

#if os(iOS) || os(macOS)
  final class PushDelegate: NSObject, UNUserNotificationCenterDelegate {
    @MainActor static weak var environment: AppEnvironment?

    @MainActor
    static func awaitEnvironment() async -> AppEnvironment? {
      if let environment { return environment }
      for _ in 0..<50 {
        try? await Task.sleep(for: .milliseconds(100))
        if let environment { return environment }
      }
      return nil
    }

    @MainActor
    static func sendDeviceToken(_ deviceToken: Data) async {
      WakePush.lastToken = deviceToken
      // The roster's Whelk Server is where the token goes; a legacy key
      // could name a row the person has since deleted.
      guard WakePush.isEnabled,
        let environment = await awaitEnvironment(),
        let hub = environment.whelkServer()?.url
      else {
        return
      }
      let bearer = environment.hubBearer(forHost: hub)
      await WakePush.send(token: deviceToken, to: hub, enabled: true, bearer: bearer)
    }

    nonisolated func userNotificationCenter(
      _ center: UNUserNotificationCenter,
      didReceive response: UNNotificationResponse
    ) async {
      let info = response.notification.request.content.userInfo
      let action = response.actionIdentifier
      if action == UNNotificationDefaultActionIdentifier, info["request"] is String {
        guard let environment = await PushDelegate.awaitEnvironment() else { return }
        await MainActor.run { environment.openWaitingForYou() }
        return
      }
      guard let conversationID = info["conversation"] as? String,
        let requestID = info["request"] as? String,
        action != UNNotificationDefaultActionIdentifier,
        action != UNNotificationDismissActionIdentifier
      else {
        return
      }
      let answer = (
        conversation: ConversationID(conversationID),
        request: PermissionRequestID(requestID),
        option: PermissionOptionID(action)
      )
      guard let environment = await PushDelegate.awaitEnvironment() else { return }
      let failure = await environment.respondToPermission(
        conversationID: answer.conversation,
        request: answer.request,
        option: answer.option
      )
      if failure != nil {
        await MainActor.run { SessionAlerts.repost(answer.request, in: answer.conversation) }
      }
    }

    nonisolated func userNotificationCenter(
      _ center: UNUserNotificationCenter,
      willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
      let conversation = notification.request.content.userInfo["conversation"] as? String
      let isVisible = await SessionAlerts.isVisible(conversation)
      return isVisible ? [] : [.banner, .sound, .list]
    }
  }

  #if os(iOS)
    extension PushDelegate: UIApplicationDelegate {
      func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
      ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
      }

      func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
      ) {
        Task { @MainActor in await Self.sendDeviceToken(deviceToken) }
      }

      func application(
        _ application: UIApplication,
        didFailToRegisterForRemoteNotificationsWithError error: Error
      ) {
      }

      func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any]
      ) async -> UIBackgroundFetchResult {
        guard let environment = await PushDelegate.awaitEnvironment() else {
          return .noData
        }
        await MainActor.run { environment.attachToArmedSessions() }
        try? await Task.sleep(for: .seconds(10))
        return .newData
      }
    }
  #elseif os(macOS)
    extension PushDelegate: NSApplicationDelegate {
      func applicationDidFinishLaunching(_ notification: Notification) {
        UNUserNotificationCenter.current().delegate = self
      }

      func application(
        _ application: NSApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
      ) {
        Task { @MainActor in await Self.sendDeviceToken(deviceToken) }
      }

      func application(
        _ application: NSApplication,
        didFailToRegisterForRemoteNotificationsWithError error: Error
      ) {
      }

      func application(
        _ application: NSApplication, didReceiveRemoteNotification userInfo: [String: Any]
      ) {
        Task { @MainActor in
          guard let environment = await PushDelegate.awaitEnvironment() else { return }
          environment.attachToArmedSessions()
        }
      }
    }
  #endif
#endif

enum SettingsKeys {
  static let approvalPolicy = "approvalPolicy"
  static let appearance = "appearance"
  static let units = "unit_system"
  static let hapticsEnabled = "hapticsEnabled"
  static let defaultSystemPrompt = "defaultSystemPrompt"
  static let lastUsedServerID = "lastUsedServerID"
  static let lastUsedModelID = "lastUsedModelID"
  static let firstAnswerMessageID = "first_answer_message_id"
  static let agentServerURL = "agentServerURL"
  static let hubServerURL = "daemonServerURL"
  static let agentModel = "agentModel"
  static let routingPreference = "routingPreference"
  static let routingRules = "routingRules"
  static let automaticRouting = "automaticRouting"
  static let menuBarConversationID = "menuBarConversationID"
  static let piHostURL = "piHostURL"
  static let wakePushEnabled = "wakePushEnabled"
  static let alertQuestion = "alertQuestion"
  static let readAloud = "readAloud"
  static let syncInviteDismissed = "sync.invite.dismissed"
  static let localhostPreviewPort = "localhostPreviewPort"
  static let piWorkspace = "piWorkspace"
  static let imageServerURL = "imageServerURL"
  static let imageDialect = "imageDialect"
  static let imageModel = "imageModel"
  static let adoptedAgentServers = "adoptedAgentServers"

  static let adoptedHubRowTokens = "adoptedHubRowTokens"

  static let completedSetupFlow = "completedSetupFlow"

  static let firstRunLanded = "firstRunLanded"

  static let syncEnabled = "syncEnabled"

  static let quickChatHotKey = "quickChatHotKey"
  static let quickChatFloats = "quickChatFloats"
  static let textScale = "textScale"

  static let diffPalette = "diffPalette"

  static let spotlightIndexing = "spotlightIndexing"

  static let siriFullAnswers = "siriFullAnswers"

  static let all = [
    appearance, hapticsEnabled, defaultSystemPrompt,
    lastUsedServerID, lastUsedModelID, firstAnswerMessageID, agentServerURL, hubServerURL,
    agentModel,
    routingRules, automaticRouting, menuBarConversationID,
    piHostURL, piWorkspace,
    imageServerURL, imageDialect, imageModel,
    adoptedAgentServers, adoptedHubRowTokens, completedSetupFlow, firstRunLanded, syncEnabled,
    quickChatHotKey, quickChatFloats, textScale, diffPalette, spotlightIndexing, siriFullAnswers,
  ]
}

extension RoutingPreference: RawRepresentable, CaseIterable, Identifiable {
  public init?(rawValue: String) { self = routingPreferenceFromStored(value: rawValue) }

  public var rawValue: String { routingPreferenceStored(preference: self) }

  public static var allCases: [RoutingPreference] { [.automatic, .alwaysOnDevice] }

  public var id: String { rawValue }

  static func stored(_ value: String?) -> RoutingPreference {
    routingPreferenceFromStored(value: value)
  }

  var label: String {
    switch self {
    case .automatic:
      return String(localized: "Automatic", comment: "Routing preference: the default.")
    case .alwaysOnDevice:
      return String(
        localized: "Only on device",
        comment: "Routing preference: never send a turn to a server."
      )
    }
  }

  var detail: String {
    switch self {
    case .automatic:
      return String(
        localized:
          "A turn runs where the conversation says. Where it says nothing, your Whelk Server takes it first, then a model server you run, then the on-device model, and a cloud provider last.",
        comment: "Explains the automatic routing preference."
      )
    case .alwaysOnDevice:
      return String(
        localized: "Nothing leaves the device. Turns the on-device model can't take are refused.",
        comment: "Explains the on-device-only routing preference."
      )
    }
  }
}

extension UnitSystem: RawRepresentable, CaseIterable, Identifiable {
  public init?(rawValue: String) { self = unitSystemFromWire(stored: rawValue) }

  public var rawValue: String { unitSystemWire(system: self) }

  public static var allCases: [UnitSystem] { [.system, .metric, .imperial] }

  public var id: String { rawValue }

  var label: String {
    switch self {
    case .system:
      return String(
        localized: "Automatic",
        comment: "Units: follow the device locale, imperial in the US and metric elsewhere."
      )
    case .metric:
      return String(localized: "Metric", comment: "Units: Celsius, kilometers, millimeters.")
    case .imperial:
      return String(localized: "Imperial", comment: "Units: Fahrenheit, miles, inches.")
    }
  }
}

extension AppearanceChoice: RawRepresentable, CaseIterable, Identifiable {
  public init?(rawValue: String) { self = appearanceFromWire(stored: rawValue) }

  public var rawValue: String { appearanceWire(appearance: self) }

  public static var allCases: [AppearanceChoice] { [.dark, .paper, .system] }

  public var id: String { rawValue }

  var label: String {
    switch self {
    case .dark:
      return String(localized: "Dark", comment: "Appearance: the dark face.")
    case .paper:
      return String(localized: "Light", comment: "Appearance: the light face. Stored as `paper`.")
    case .system:
      return String(
        localized: "System",
        comment: "Appearance: follow whatever the operating system is set to."
      )
    }
  }

  var colorScheme: ColorScheme? {
    switch self {
    case .dark: .dark
    case .paper: .light
    case .system: nil
    }
  }

  #if os(macOS)
    var nsAppearance: NSAppearance? {
      switch self {
      case .dark: NSAppearance(named: .darkAqua)
      case .paper: NSAppearance(named: .aqua)
      case .system: nil
      }
    }

    @MainActor
    func applyToApp() {
      NSApplication.shared.appearance = nsAppearance
    }
  #endif
}
