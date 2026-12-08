import SwiftUI
import WhelkKit

struct CrossDeviceSyncSection: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @AppStorage(SettingsKeys.syncEnabled) private var syncEnabled = false
  @State private var status: Status = .idle
  @State private var showLink = false
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
  #endif

  private var linkOpensAsSheet: Bool {
    #if os(iOS)
      return sizeClass == .compact
    #else
      return true
    #endif
  }

  private enum Status: Equatable {
    case idle
    case running
    case done
    case failed(String)
  }

  private var hasServer: Bool { appEnvironment.whelkServer() != nil }

  var body: some View {
    Section {
      if hasServer {
        serverControls
      } else {
        noServerState
      }
    } header: {
      ledgerSectionHeader(
        "Cross-device sync",
        help:
          "Moves your chat history, settings and presets between your own devices, through the Whelk Server you run. A server's address and key stay on each device. The key that seals it stays on your devices. The server keeps only sealed copies, and it cannot read them. Turn this on to start a sync circle, then link each other device to it."
      )
    }
  }

  @ViewBuilder private var serverControls: some View {
    Toggle("Sync across your devices", isOn: $syncEnabled)
      .accessibilityIdentifier("sync-toggle")
      .onChange(of: syncEnabled) { _, on in
        if on { startCircleIfNeeded() }
        appEnvironment.syncScheduler.refresh()
      }
    if linkOpensAsSheet {
      Button {
        showLink = true
      } label: {
        Label("Link a device", systemImage: "qrcode")
      }
      .accessibilityIdentifier("sync-link-button")
      .ledgerSheet(isPresented: $showLink) {
        NavigationStack {
          LinkDeviceView().environment(appEnvironment)
        }
      }
    } else {
      NavigationLink {
        LinkDeviceView().environment(appEnvironment)
      } label: {
        Label("Link a device", systemImage: "qrcode")
      }
      .accessibilityIdentifier("sync-link-button")
    }
    if syncEnabled {
      Button {
        Task { await syncNow() }
      } label: {
        Label(
          status == .running ? "Syncing…" : "Sync now",
          systemImage: "arrow.triangle.2.circlepath")
      }
      .disabled(status == .running)
      .accessibilityIdentifier("sync-now-button")
      syncStateView
    }
  }

  @ViewBuilder private var syncStateView: some View {
    let state = appEnvironment.syncScheduler.status
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 6) {
        Image(systemName: Self.phaseGlyph(state.phase))
          .foregroundStyle(
            state.phase == .error ? WhelkColor.danger : WhelkColor.secondary)
        Text(Self.phaseLabel(state.phase))
          .foregroundStyle(WhelkColor.foreground)
      }
      .accessibilityIdentifier("sync-state")
      if state.phase == .error, let reason = state.error {
        Text(reason)
          .foregroundStyle(WhelkColor.danger)
          .accessibilityIdentifier("sync-error")
      }
      if state.phase == .offline {
        Text(
          "Offline. Whelk cannot reach your server. Check it is running and this device is on the network."
        )
        .foregroundStyle(WhelkColor.secondary)
      }
      Text(Self.lastSyncedLabel(state.lastSyncedAtSecs))
        .foregroundStyle(WhelkColor.secondary)
        .accessibilityIdentifier("sync-last")
      if state.pendingToSend > 0 {
        Text(Self.waitingToSendLabel(Int(state.pendingToSend)))
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityIdentifier("sync-pending-send")
      }
      if state.pendingToApply > 0 {
        Text(Self.waitingToApplyLabel(Int(state.pendingToApply)))
          .foregroundStyle(WhelkColor.secondary)
      }
    }
    .font(WhelkFont.text(.footnote))
  }

  static func phaseGlyph(_ phase: SyncPhase) -> String {
    switch phase {
    case .stopped: return "pause.circle"
    case .idle: return "checkmark"
    case .syncing: return "arrow.clockwise"
    case .offline: return "wifi.slash"
    case .error: return "exclamationmark.triangle"
    }
  }

  static func phaseLabel(_ phase: SyncPhase) -> String {
    switch phase {
    case .stopped:
      return String(
        localized: "Sync is off", comment: "Sync state when the scheduler is not running.")
    case .idle:
      return String(
        localized: "Up to date", comment: "Sync state when every device holds the same record.")
    case .syncing:
      return String(localized: "Syncing…", comment: "Sync state while a push or pull runs.")
    case .offline:
      return String(
        localized: "Offline", comment: "Sync state when the device cannot reach its server.")
    case .error:
      return String(localized: "Sync error", comment: "Sync state when the last run failed.")
    }
  }

  static func lastSyncedLabel(_ secs: Int64?) -> String {
    guard let secs else {
      return String(
        localized: "Never synced", comment: "Shown when sync has not finished a run yet.")
    }
    let formatter = RelativeDateTimeFormatter()
    let when = formatter.localizedString(
      for: Date(timeIntervalSince1970: TimeInterval(secs)), relativeTo: Date())
    return String(
      localized: "Last synced \(when)",
      comment:
        "Shown with the time of the last successful sync. The placeholder is a relative time."
    )
  }

  static func waitingToSendLabel(_ count: Int) -> String {
    String(
      localized: "\(count) waiting to send",
      comment: "The count of local writes that still wait to send to the server.")
  }

  static func waitingToApplyLabel(_ count: Int) -> String {
    String(
      localized: "\(count) waiting to apply",
      comment: "The count of received writes that still wait to fold into the record.")
  }

  @ViewBuilder private var noServerState: some View {
    Toggle("Sync across your devices", isOn: .constant(false))
      .disabled(true)
      .accessibilityIdentifier("sync-toggle")
    Text(
      "Sync needs a Whelk Server you run. Pair a server first, then turn this on to start a sync circle."
    )
    .font(WhelkFont.text(.footnote))
    .foregroundStyle(WhelkColor.secondary)
    .accessibilityIdentifier("sync-needs-server")
  }

  private func startCircleIfNeeded() {
    let secrets = KeychainSecretStore()
    let existing = (try? SyncKey.load(in: secrets)) ?? nil
    if existing == nil {
      _ = try? SyncKey.mint(in: secrets)
    }
  }

  private func syncNow() async {
    guard let server = appEnvironment.whelkServer() else { return }
    let secrets = KeychainSecretStore()
    guard let hex = (try? SyncKey.load(in: secrets)) ?? nil,
      let keyBytes = SyncKey.bytes(hex)
    else {
      status = .failed(
        String(
          localized: "Link a device first to start a sync circle.",
          comment: "Shown when Sync now runs with no sync key on the device."))
      return
    }
    guard let deviceHex = try? DeviceKey.loadOrCreate(in: secrets),
      let deviceBytes = DeviceKey.bytes(deviceHex),
      let device = devicePublicKey(secretKey: Data(deviceBytes))
    else {
      status = .failed(
        String(
          localized: "This device has no identity key yet. Open a conversation, then try again.",
          comment: "Shown when Sync now cannot read the device key."))
      return
    }
    status = .running
    do {
      try await SyncFold.syncAll(
        store: appEnvironment.conversations, presets: appEnvironment.presets,
        baseURL: server.url, token: server.token,
        syncKey: Data(keyBytes), device: device)
      status = .done
    } catch {
      status = .failed(
        Self.syncFailureMessage(error, host: server.url.host ?? server.url.absoluteString))
    }
  }

  static func syncFailureMessage(_ error: Error, host: String) -> String {
    switch error {
    case AdapterError.http(let statusCode, _):
      return httpFailureMessage(statusCode, host: host)
    case _ where isTransportFailure(error):
      return String(
        localized: "Sync could not reach your server. Check it is running, then try again.",
        comment: "Shown when a sync run cannot open a connection to the Whelk Server.")
    case AdapterError.serverAnswerUnreadable:
      return String(
        localized:
          "\(host) sent a sync answer this device could not read. Update Whelk Server and this app, then try again.",
        comment:
          "Shown when the server answers a sync call in a shape the app cannot read. The placeholder is the host."
      )
    default:
      let detail = String(describing: error)
      return String(
        localized: "Sync failed on this device, not on the server. (\(detail)) Try again.",
        comment:
          "Shown when a sync run fails in the app after the server answered. The placeholder is the error detail."
      )
    }
  }

  static func isTransportFailure(_ error: Error) -> Bool {
    switch error {
    case AdapterError.agentUnreachable, AdapterError.network, AdapterError.connectivityTimeout,
      is URLError:
      return true
    default:
      return false
    }
  }

  private static func httpFailureMessage(_ statusCode: Int, host: String) -> String {
    switch statusCode {
    case 401, 403:
      return String(
        localized:
          "This device's access to \(host) expired, or the server was set up again. Add the server again to restore sync.",
        comment: "Shown when the server refuses the sync token. The placeholder is the host.")
    default:
      return String(
        localized:
          "\(host) refused the sync and answered \(statusCode). Check the server, then try again.",
        comment:
          "Shown when a sync run gets an unexpected HTTP status. The placeholders are the host and the status code."
      )
    }
  }
}

struct LinkDeviceView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @AppStorage(SettingsKeys.syncEnabled) private var syncEnabled = false

  @State private var phase: Phase = .choose
  @State private var holder: SyncLinkDriver.Holder?
  @State private var joiner: SyncLinkDriver.Joiner?
  @State private var linkID = ""
  @State private var showScanner = false

  private enum Phase: Equatable {
    case choose
    case holderWaiting(String)
    case holderCode(String)
    case joinerEntry
    case joinerWorking
    case joinerCode(String)
    case delivering
    case done
    case failed(String)
  }

  var body: some View {
    Form {
      switch phase {
      case .choose:
        chooseSection
      case .holderWaiting(let id):
        holderWaitingSection(id)
      case .holderCode(let code):
        codeSection(code, confirm: deliver)
      case .joinerEntry:
        joinerEntrySection
      case .joinerWorking:
        workingSection
      case .joinerCode(let code):
        codeSection(code, confirm: receive)
      case .delivering:
        workingSection
      case .done:
        doneSection
      case .failed(let message):
        failureSection(message)
      }
    }
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 460, idealWidth: 500, minHeight: 380)
    #endif
    .ledgerSheet(isPresented: $showScanner) { scannerSheet }
    .navigationTitle("Link a device")
    .inlineNavigationTitle()
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
  }

  private var chooseSection: some View {
    Section {
      Button {
        showCode()
      } label: {
        Label("Show a code", systemImage: "qrcode")
      }
      .accessibilityIdentifier("link-show-code")
      Button {
        phase = .joinerEntry
      } label: {
        Label("Enter a code", systemImage: "keyboard")
      }
      .accessibilityIdentifier("link-enter-code")
    } footer: {
      Text(
        "One device shows a code and the other enters it. Do this on a device already in your sync circle, and on the device you are adding. The key moves straight between them, sealed. Your server cannot read it."
      )
    }
  }

  private func holderWaitingSection(_ id: String) -> some View {
    Section {
      PartnerQRCode(text: id)
        .frame(width: 220, height: 220)
        .frame(maxWidth: .infinity)
        .accessibilityLabel("Link code")
        .accessibilityIdentifier("link-qr")
      LabeledContent("Link code") {
        Text(id)
          .ledgerData()
          .textSelection(.enabled)
      }
      HStack {
        ProgressView()
        Text("Waiting for the other device…")
          .foregroundStyle(WhelkColor.foreground)
      }
    } header: {
      Text("Show a code").ledgerSectionLabel()
    } footer: {
      Text(
        "On the device you are adding, choose Enter a code, then scan this QR code or type this link code."
      )
    }
  }

  private var joinerEntrySection: some View {
    Section {
      Button {
        showScanner = true
      } label: {
        Label("Scan QR code", systemImage: "qrcode.viewfinder")
      }
      .accessibilityIdentifier("link-scan-qr")
      TextField("Link code", text: $linkID)
        .monospaced()
        .noAutocapitalization()
        .autocorrectionDisabled()
        .accessibilityIdentifier("link-id-field")
      Button {
        connect()
      } label: {
        Label("Continue", systemImage: "link")
      }
      .disabled(linkID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
      .accessibilityIdentifier("link-continue")
    } header: {
      Text("Enter a code").ledgerSectionLabel()
    } footer: {
      Text("Scan the QR code the other device shows, or type the link code it shows.")
    }
  }

  private var scannerSheet: some View {
    CodeScannerView(
      title: "Scan to Link",
      hint: "Point the camera at the QR code the other device shows.",
      deniedDescription:
        "Whelk needs the camera to scan a link QR. Turn it on in Settings, or cancel and type the link code instead.",
      unavailableDescription:
        "This device has no camera to scan with. Cancel and type the link code instead."
    ) { scanned in
      showScanner = false
      linkID = scanned
      connect()
    }
  }

  private func codeSection(_ code: String, confirm: @escaping () -> Void) -> some View {
    Section {
      VStack(alignment: .leading, spacing: 8) {
        Text(code)
          .ledgerData()
          .foregroundStyle(WhelkColor.foreground)
          .textSelection(.enabled)
          .accessibilityIdentifier("link-code")
        Text("Check this code matches on both devices before you confirm.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      }
      Button {
        confirm()
      } label: {
        Text("Codes match")
          .frame(maxWidth: .infinity)
      }
      .ledgerProminentButton()
      .accessibilityIdentifier("link-confirm")
      Button("The codes are different") {
        phase = .failed(
          String(
            localized:
              "The codes did not match, so nothing was shared. Start again on both devices.",
            comment: "Shown when the person reports the link codes differ."))
      }
      .foregroundStyle(WhelkColor.danger)
    } header: {
      Text("Confirm the code").ledgerSectionLabel()
    }
  }

  private var workingSection: some View {
    Section {
      HStack {
        ProgressView()
        Text("Working…")
          .foregroundStyle(WhelkColor.foreground)
      }
    }
  }

  private var doneSection: some View {
    Section {
      Label {
        Text("This device joined your sync circle.")
      } icon: {
        Image(systemName: "checkmark.circle.fill")
          .foregroundStyle(WhelkColor.success)
      }
      Button("Done") { dismiss() }
        .accessibilityIdentifier("link-done")
    }
  }

  private func failureSection(_ message: String) -> some View {
    Section {
      Label {
        Text(message)
      } icon: {
        Image(systemName: "exclamationmark.triangle.fill")
      }
      .font(WhelkFont.text(.footnote))
      .foregroundStyle(WhelkColor.danger)
      .accessibilityIdentifier("link-error")
      Button("Start again") { phase = .choose }
    }
  }

  private func showCode() {
    guard let server = appEnvironment.whelkServer() else {
      phase = .failed(serverMissing)
      return
    }
    phase = .delivering
    Task {
      do {
        let offered = try await SyncLinkDriver.holderOffer(
          baseURL: server.url, token: server.token)
        holder = offered
        phase = .holderWaiting(offered.id)
        let code = try await SyncLinkDriver.holderCode(
          offered, baseURL: server.url, token: server.token)
        phase = .holderCode(code)
      } catch {
        phase = .failed(failureMessage(error))
      }
    }
  }

  private func deliver() {
    guard let server = appEnvironment.whelkServer(), let holder else {
      phase = .failed(serverMissing)
      return
    }
    let secrets = KeychainSecretStore()
    guard let hex = (try? SyncKey.load(in: secrets)) ?? nil, let keyBytes = SyncKey.bytes(hex)
    else {
      phase = .failed(
        String(
          localized: "This device is not in a sync circle yet. Turn on sync first.",
          comment: "Shown when the holder has no sync key to deliver."))
      return
    }
    phase = .delivering
    Task {
      do {
        try await SyncLinkDriver.holderDeliver(
          holder, baseURL: server.url, token: server.token, syncKey: Data(keyBytes))
        phase = .done
      } catch {
        phase = .failed(failureMessage(error))
      }
    }
  }

  private func connect() {
    guard let server = appEnvironment.whelkServer() else {
      phase = .failed(serverMissing)
      return
    }
    let id = linkID.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !id.isEmpty else { return }
    phase = .joinerWorking
    Task {
      do {
        let begun = try await SyncLinkDriver.joinerBegin(
          baseURL: server.url, token: server.token, id: id)
        joiner = begun
        let code = try await SyncLinkDriver.joinerCode(
          begun, baseURL: server.url, token: server.token)
        phase = .joinerCode(code)
      } catch {
        phase = .failed(failureMessage(error))
      }
    }
  }

  private func receive() {
    guard let server = appEnvironment.whelkServer(), let joiner else {
      phase = .failed(serverMissing)
      return
    }
    phase = .delivering
    Task {
      do {
        let key = try await SyncLinkDriver.joinerReceive(
          joiner, baseURL: server.url, token: server.token)
        let hex = key.map { String(format: "%02x", $0) }.joined()
        try SyncKey.save(hex, in: KeychainSecretStore())
        syncEnabled = true
        appEnvironment.syncScheduler.refresh()
        phase = .done
      } catch {
        phase = .failed(failureMessage(error))
      }
    }
  }

  private func failureMessage(_ error: Error) -> String {
    if case SyncLinkFailure.outOfOrder = error {
      return outOfOrder
    }
    return linkFailed
  }

  private var outOfOrder: String {
    String(
      localized:
        "The pairing steps arrived out of order, so nothing was shared. Start again on both devices.",
      comment: "Shown when the device-link handshake runs its steps out of order.")
  }

  private var serverMissing: String {
    String(
      localized: "Pair a Whelk Server first. A sync circle links your devices through it.",
      comment: "Shown when device linking runs with no Whelk Server configured.")
  }

  private var linkFailed: String {
    String(
      localized:
        "The link could not finish. Check both devices reach your server, then start again.",
      comment: "Shown when the device-link handshake fails to complete.")
  }
}
