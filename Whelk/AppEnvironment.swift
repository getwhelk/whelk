import Foundation
import Observation
import WhelkCore
import WhelkKit
import WhelkSSH
import os

#if os(iOS)
  import UIKit
#endif

func monotonicMillis() -> UInt64 {
  DispatchTime.now().uptimeNanoseconds / 1_000_000
}

@MainActor
@Observable
final class AppEnvironment {
  private(set) var conversations: ConversationStore
  private(set) var mentionGrants: MentionGrantStore
  private(set) var unrepairedConversations: [ConversationID] = []
  private(set) var presetRepair = PresetStampRepair.Outcome()
  private(set) var servers: ServerStore
  private(set) var catalog: ModelCatalog
  private(set) var attachments: AttachmentStore
  private(set) var projects: ProjectStore
  private(set) var presets: PresetStore
  let policies: TeamPolicyStore
  private(set) var policyRevision = 0
  let agentSecret = AgentServerSecret()

  @ObservationIgnored private(set) lazy var syncScheduler = SyncScheduler(
    conversations: { [unowned self] in self.conversations },
    presets: { [unowned self] in self.presets },
    server: { [unowned self] in self.whelkServer() })

  private(set) var databaseFailure: DatabaseOpenFailure?

  struct DatabaseOpenFailure: Sendable, Equatable {
    let path: String?
    let reason: String?
    let underlying: String
    let offersNewRecord: Bool
  }

  private var runners: [ConversationID: SessionRunner] = [:]

  private var armTasks: [ConversationID: Task<Void, Never>] = [:]

  struct SeededServer {
    let url: URL
    let model: String
    var longConversation: Int?
  }

  // The seat lease store. In memory for tests so a seat-paired state is
  // reachable without the keychain; the keychain otherwise.
  let seatStore: SeatStore

  init(
    inMemory: Bool = false, seed: SeededServer? = nil, policies: TeamPolicyStore = TeamPolicyStore()
  ) {
    self.policies = policies
    seatStore = SeatStore(
      secrets: inMemory
        ? InMemorySecretStore()
        : KeychainSecretStore(service: SeatStore.service, migratesToNewDevices: true))
    let placeholder = Self.throwawayRecord()
    let placeholderServers = ServerStore(record: placeholder, secrets: KeychainSecretStore())
    conversations = ConversationStore(record: placeholder, projector: RustProjector())
    servers = placeholderServers
    catalog = ModelCatalog(serverStore: placeholderServers)
    attachments = AttachmentStore(record: placeholder)
    projects = ProjectStore(record: placeholder)
    presets = PresetStore(record: placeholder)
    mentionGrants = MentionGrantStore(record: placeholder)
    seededServer = inMemory ? seed : nil
    Task { await self.openRecordAtLaunch(inMemory: inMemory) }
  }

  private(set) var isRecordOpen = false
  @ObservationIgnored private var recordWaiters: [CheckedContinuation<Void, Never>] = []

  func recordOpened() async {
    guard !isRecordOpen else { return }
    await withCheckedContinuation { recordWaiters.append($0) }
  }

  private func openRecordAtLaunch(inMemory: Bool) async {
    await openRecord(inMemory: inMemory)
    #if DEBUG
      seedLongConversation()
    #endif
    applyRetention()
    watchSyncedFields()
    watchServerRoster()
    startSpotlight()
    startIntents()
    markRecordOpen()
    Task { await drainAllFollowUps() }
  }

  @ObservationIgnored private var resolvingModels: Set<String> = []
  @ObservationIgnored private var policyServers: [String]?

  private func noteWhelkServers(in roster: [ServerConfig]) {
    let hubs = roster.filter { $0.kind == .whelkHub }.map {
      "\($0.id.rawValue) \($0.baseURL.absoluteString)"
    }
    guard hubs != policyServers else { return }
    policyServers = hubs
    Task { await refreshManagedPolicy() }
  }

  func refreshManagedPolicy(urlSession: URLSession? = nil) async {
    let hubs = ((try? servers.agentServers()) ?? []).filter { $0.kind == .whelkHub }
    if hubs.isEmpty {
      policies.adoptManagedAnswer(nil)
    }
    for hub in hubs {
      let answer = await ManagedPolicyClient.fetch(
        baseURL: hub.baseURL, token: hubBearer(forHost: hub.baseURL), urlSession: urlSession)
      policies.adoptManagedAnswer(answer)
    }
    policyRevision &+= 1
    applyRetention()
  }

  func applyRetention() {
    guard let cutoff = policies.retentionCutoffMs() else { return }
    _ = try? conversations.pruneConversations(updatedBeforeMs: cutoff)
  }

  private func watchServerRoster() {
    Task { [weak self] in
      guard let stream = self?.servers.observeServers() else { return }
      do {
        for try await roster in stream {
          self?.noteWhelkServers(in: roster)
          await self?.resolveMissingModels(in: roster)
        }
      } catch {}
    }
  }

  private func resolveMissingModels(in roster: [ServerConfig]) async {
    for server in roster
    where server.kind != .onDevice && server.defaultModel == nil && server.cachedModels.isEmpty {
      guard !resolvingModels.contains(server.id.rawValue) else { continue }
      resolvingModels.insert(server.id.rawValue)
      await resolveModel(for: server)
    }
  }

  private func resolveModel(for server: ServerConfig) async {
    defer { resolvingModels.remove(server.id.rawValue) }
    let models = (try? await catalog.models(for: server, refresh: true)) ?? []
    guard let first = models.first?.id else { return }
    guard var saved = try? servers.server(id: server.id), saved.defaultModel == nil else { return }
    saved.defaultModel = first
    try? servers.save(saved)
  }

  private func markRecordOpen() {
    isRecordOpen = true
    let waiters = recordWaiters
    recordWaiters = []
    for waiter in waiters { waiter.resume() }
  }

  @ObservationIgnored private var syncedFieldWatchers: [any NSObjectProtocol] = []
  @ObservationIgnored var spotlightConversationWatcher: Task<Void, Never>?
  @ObservationIgnored private var syncDevice: String?
  @ObservationIgnored private var syncedSettings: [String?] = []

  private func watchSyncedFields() {
    let center = NotificationCenter.default
    for name in [UserDefaults.didChangeNotification, PresetStore.didChange] {
      syncedFieldWatchers.append(
        center.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in
          let presetsChanged = name == PresetStore.didChange
          Task { @MainActor in self?.noteSyncedFields(presetsChanged: presetsChanged) }
        })
    }
    noteSyncedFields(presetsChanged: true)
  }

  private func noteSyncedFields(presetsChanged: Bool) {
    let settings = syncedSettingKeys().map { UserDefaults.standard.string(forKey: $0) }
    guard presetsChanged || settings != syncedSettings else { return }
    syncedSettings = settings
    if syncDevice == nil {
      syncDevice = (try? DeviceKey.loadOrCreate(in: KeychainSecretStore()))
        .flatMap(DeviceKey.bytes)
        .flatMap { devicePublicKey(secretKey: Data($0)) }
    }
    guard let syncDevice else { return }
    FieldSync.note(
      conversations: conversations, presets: presets, defaults: .standard, device: syncDevice)
    syncScheduler.refresh()
    syncScheduler.poke()
  }

  #if DEBUG
    private func seedParkedApproval(in conversationID: ConversationID) {
      let message = MessageID("seed-parked")
      let call = ToolCallID("seed-call")
      _ = try? conversations.appendBatch(
        seedFinishedWorkTurn() + [
          .messageStart(MessageStart(messageID: message, role: .assistant)),
          .toolCallStart(ToolCallStart(toolCallID: call, messageID: message, name: "forge.push")),
          .permissionRequest(
            PermissionRequest(
              requestID: PermissionRequestID("seed-request"), toolCallID: call,
              title: "Allow forge.push?", detail: "git push origin feature/overnight",
              options: [
                PermissionOption(id: PermissionOptionID("once"), label: "Allow once", kind: .allow),
                PermissionOption(id: PermissionOptionID("deny"), label: "Deny", kind: .deny),
              ], kind: "forge.push")),
        ], to: conversationID,
        binding: AgentBindingChange(harness: .whelkHub, sessionID: "seed-armed-session"))
    }

    private func seedFinishedWorkTurn() -> [SessionEvent] {
      func said(_ id: String, _ role: Role, _ text: String) -> [SessionEvent] {
        [
          .messageStart(MessageStart(messageID: MessageID(id), role: role)),
          .messageDelta(MessageDelta(messageID: MessageID(id), text: text)),
        ]
      }
      func ended(_ id: String, _ reason: StopReason) -> SessionEvent {
        .messageEnd(MessageEnd(messageID: MessageID(id), stopReason: reason))
      }
      func ran(_ id: String, in message: String, _ name: String, _ status: ToolCallStatus)
        -> [SessionEvent]
      {
        [
          .toolCallStart(
            ToolCallStart(toolCallID: ToolCallID(id), messageID: MessageID(message), name: name)),
          .toolCallUpdate(
            ToolCallUpdate(
              toolCallID: ToolCallID(id), argumentsFragment: "{\"command\":\"swift test\"}")),
          .toolCallEnd(ToolCallEnd(toolCallID: ToolCallID(id), status: status, result: "exit 0")),
        ]
      }
      return said("seed-ask", .user, "Fix the flaky test.") + [ended("seed-ask", .natural)]
        + said("seed-round-1", .assistant, "Reading the test first.")
        + ran("seed-read", in: "seed-round-1", "read_file", .completed)
        + ran("seed-run", in: "seed-round-1", "bash", .failed)
        + [ended("seed-round-1", .toolUse)]
        + [.messageStart(MessageStart(messageID: MessageID("seed-round-2"), role: .assistant))]
        + ran("seed-fix", in: "seed-round-2", "bash", .completed)
        + [
          .messageDelta(
            MessageDelta(
              messageID: MessageID("seed-round-2"),
              text: "The test waited on a fixed sleep. It now waits for the ready signal.")),
          ended("seed-round-2", .natural),
        ]
        + said("seed-push", .user, "Push it.") + [ended("seed-push", .natural)]
    }

    private func seedBrokenSeal() {
      let user = MessageID("seed-user")
      let assistant = MessageID("seed-assistant")
      guard
        let id = try? conversations.createConversation(title: "Seeded broken seal").id,
        (try? conversations.appendBatch(
          [
            .messageStart(MessageStart(messageID: user, role: .user)),
            .messageDelta(MessageDelta(messageID: user, text: "What changed?")),
            .messageEnd(MessageEnd(messageID: user, stopReason: .natural)),
            .messageStart(MessageStart(messageID: assistant, role: .assistant)),
            .messageDelta(MessageDelta(messageID: assistant, text: "Nothing, until now.")),
            .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)),
            .done(Done()),
          ], to: id)) != nil
      else {
        fatalError("-whelk-seed-broken-seal could not write the conversation")
      }
      _ = try? conversations.applyRemoteEvent(
        conversationID: id, device: "", seq: 1_000, timestampMillis: 1_700_000_000_000,
        typeTag: "done", payload: "{\"type\":\"done\"}", chain: "edited")
    }

    private func seedFailedRoute() {
      let down = ServerConfig(
        name: "Down", baseURL: URL(string: "http://127.0.0.1:9")!, defaultModel: "down-model")
      let user = MessageID("seed-route-user")
      guard (try? servers.save(down)) != nil,
        var record = try? conversations.createConversation(title: "Seeded failed route")
      else {
        fatalError("-whelk-seed-failed-route could not write the conversation")
      }
      record.serverId = down.id
      record.modelId = down.defaultModel
      try? conversations.updateConversation(record)
      _ = try? conversations.appendBatch(
        [
          .messageStart(MessageStart(messageID: user, role: .user)),
          .messageDelta(MessageDelta(messageID: user, text: "Plan a day in Porto.")),
          .messageEnd(MessageEnd(messageID: user, stopReason: .natural)),
          .error(
            AdapterError.network(.cannotConnectToHost, description: "seeded")
              .sessionError(messageID: nil)),
          .done(Done()),
        ], to: record.id)
    }

    private func seedDocument() {
      let assistant = MessageID("seed-document-reply")
      let revisions = [
        "# Porto\n\nDay one: Ribeira.", "# Porto\n\nDay one: Ribeira.\nDay two: Foz.",
      ]
      var events: [SessionEvent] = [
        .messageStart(MessageStart(messageID: assistant, role: .assistant))
      ]
      for (index, markdown) in revisions.enumerated() {
        let call = ToolCallID(rawValue: "seed-document-\(index)")
        let arguments = try? JSONSerialization.data(
          withJSONObject: ["document": "porto", "title": "Porto plan", "markdown": markdown])
        events += [
          .toolCallStart(
            ToolCallStart(toolCallID: call, messageID: assistant, name: "document_write")),
          .toolCallUpdate(
            ToolCallUpdate(
              toolCallID: call,
              argumentsFragment: String(decoding: arguments ?? Data(), as: UTF8.self))),
          .toolCallEnd(ToolCallEnd(toolCallID: call, status: .completed)),
        ]
      }
      events += [
        .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)), .done(Done()),
      ]
      guard let id = try? conversations.createConversation(title: "Seeded document").id,
        (try? conversations.appendBatch(events, to: id)) != nil
      else {
        fatalError("-whelk-seed-document could not write the conversation")
      }
    }

    private func seedBoard() {
      let project = ProjectRecord(name: "Seeded project")
      let reply = MessageID("seed-board-reply")
      let cards: [[String: Any]] = [
        [
          "card": "launch", "kind": "status", "title": "Launch", "state": "On track",
          "line": "Docs next.",
        ],
        ["card": "steps", "kind": "checklist", "title": "Steps", "items": ["Write docs", "Ship"]],
        [
          "card": "budget", "kind": "table", "title": "Budget", "columns": ["Item", "Cost"],
          "rows": [["Venue", "100"]],
        ],
      ]
      var events: [SessionEvent] = [.messageStart(MessageStart(messageID: reply, role: .assistant))]
      for (index, card) in cards.enumerated() {
        let call = ToolCallID(rawValue: "seed-card-\(index)")
        let data = (try? JSONSerialization.data(withJSONObject: card)) ?? Data()
        events += [
          .toolCallStart(ToolCallStart(toolCallID: call, messageID: reply, name: "card_pin")),
          .toolCallUpdate(
            ToolCallUpdate(
              toolCallID: call, argumentsFragment: String(decoding: data, as: UTF8.self))),
          .toolCallEnd(ToolCallEnd(toolCallID: call, status: .completed)),
        ]
      }
      events += [.messageEnd(MessageEnd(messageID: reply, stopReason: .natural)), .done(Done())]
      guard (try? projects.save(project)) != nil,
        let id = try? conversations.createConversation(title: "Seeded board", projectID: project.id)
          .id,
        (try? conversations.appendBatch(events, to: id)) != nil
      else {
        fatalError("-whelk-seed-board could not write the project")
      }
    }
  #endif

  private static func throwawayRecord() -> WhelkRecord {
    // swiftlint:disable:next force_try
    try! WhelkRecord.inMemory()
  }

  func reopenRecord() async {
    isRecordOpen = false
    for conversationID in Array(readers.keys) { stopReading(conversationID) }
    liveTranscripts.removeAll()
    liveTranscriptUses.removeAll()
    await openRecord(inMemory: openedInMemory)
    runners.removeAll()
    markRecordOpen()
  }

  private var openedInMemory = false

  private let seededServer: SeededServer?

  private struct OpenedRecord: Sendable {
    let record: WhelkRecord
    let conversations: ConversationStore
    let unrepaired: [ConversationID]
  }

  private nonisolated static func openDatabase(inMemory: Bool) throws -> OpenedRecord {
    let record: WhelkRecord
    if inMemory {
      record = try WhelkRecord.inMemory(deviceSecrets: InMemorySecretStore())
    } else {
      let support = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
      )
      let directory = support.appending(path: "Whelk", directoryHint: .isDirectory)
      try FileManager.default.createDirectory(
        at: directory,
        withIntermediateDirectories: true,
        attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
      )
      record = try WhelkRecord.open(
        path: directory.appending(path: "whelk.sqlite").path,
        secrets: KeychainSecretStore(migratesToNewDevices: true),
        deviceSecrets: KeychainSecretStore()
      )
    }
    let conversations = ConversationStore(record: record, projector: RustProjector())
    let unrepaired = (try? conversations.repairInterruptedConversations()) ?? []
    return OpenedRecord(record: record, conversations: conversations, unrepaired: unrepaired)
  }

  private func openRecord(inMemory: Bool) async {
    let signpost = SpeedSignposts.signposter.beginInterval(SpeedSignposts.openRecord)
    defer { SpeedSignposts.signposter.endInterval(SpeedSignposts.openRecord, signpost) }
    openedInMemory = inMemory
    databaseFailure = nil
    #if os(iOS)
      let adoption = UIApplication.shared.beginBackgroundTask(expirationHandler: nil)
      defer { UIApplication.shared.endBackgroundTask(adoption) }
    #endif
    let opening = Task.detached(priority: .userInitiated) {
      try Self.openDatabase(inMemory: inMemory)
    }
    do {
      let opened = try await opening.value
      let record = opened.record
      conversations = opened.conversations
      servers = ServerStore(
        record: record,
        secrets: inMemory ? InMemorySecretStore() : KeychainSecretStore())
      catalog = ModelCatalog(serverStore: servers)
      #if DEBUG
        if let seed = seededServer,
          !ProcessInfo.processInfo.arguments.contains("-whelk-seed-seat")
        {
          do {
            try servers.save(
              ServerConfig(
                name: "Mock", baseURL: seed.url, kind: .openAICompat, dialect: .lmStudio,
                defaultModel: seed.model))
          } catch {
            fatalError("-whelk-seed-server could not write the row: \(error)")
          }
        }
        if ProcessInfo.processInfo.arguments.contains("-whelk-seed-shared-server") {
          do {
            try servers.save(
              ServerConfig(
                name: "Shared Studio",
                baseURL: URL(string: "http://shared-studio.local:41235")!,
                kind: .whelkHub, dialect: .generic, defaultModel: "qwen3",
                sharedFrom: "Field Ops"))
            policies.setPolicyJSON(
              encodePolicy(
                policy: TeamPolicy(
                  setBy: "Field Ops", lockServers: true, allowCloud: true,
                  connectorAllowlist: nil)))
          } catch {
            fatalError("-whelk-seed-shared-server could not write the row: \(error)")
          }
        }
        if seededServer != nil,
          ProcessInfo.processInfo.arguments.contains("-whelk-seed-armed")
        {
          let armed = try? conversations.createConversation(
            title: "Seeded work session", agentSessionID: "seed-armed-session")
          if let armed, ProcessInfo.processInfo.arguments.contains("-whelk-seed-parked") {
            seedParkedApproval(in: armed.id)
          }
          if var armed, ProcessInfo.processInfo.arguments.contains("-whelk-seed-changes") {
            armed.agentHarness = .whelkHub
            armed.agentHost = seededServer?.url.absoluteString
            try? conversations.updateConversation(armed)
          }
        }
        if seededServer != nil,
          ProcessInfo.processInfo.arguments.contains("-whelk-seed-broken-seal")
        {
          seedBrokenSeal()
        }
        if seededServer != nil,
          ProcessInfo.processInfo.arguments.contains("-whelk-seed-failed-route")
        {
          seedFailedRoute()
        }
        if seededServer != nil, ProcessInfo.processInfo.arguments.contains("-whelk-seed-document") {
          seedDocument()
        }
        if let url = seededServer?.url,
          ProcessInfo.processInfo.arguments.contains("-whelk-seed-agents")
        {
          guard saveAgentServer(kind: .whelkHub, url: url, name: "Mock Server", token: "mock-token")
          else {
            fatalError("-whelk-seed-agents could not write the Whelk Server row")
          }
        }
        if ProcessInfo.processInfo.arguments.contains("-whelk-seed-agents-unreachable") {
          guard let url = URL(string: "http://127.0.0.1:9"),
            saveAgentServer(kind: .whelkHub, url: url, name: "Unreachable")
          else {
            fatalError("-whelk-seed-agents-unreachable could not write the Whelk Server row")
          }
        }
        if let url = seededServer?.url,
          ProcessInfo.processInfo.arguments.contains("-whelk-seed-seat")
        {
          guard
            saveAgentServer(kind: .whelkHub, url: url, name: "Mock Server", matchingAddress: true)
          else {
            fatalError("-whelk-seed-seat could not write the Whelk Server row")
          }
          do {
            try seatStore.setIssuer(url.absoluteString)
            if let id = hubServerID(forHost: url) { try seatStore.setServer(id) }
            try seatStore.setLease("mock-token")
          } catch {
            fatalError("-whelk-seed-seat could not store the seat lease: \(error)")
          }
        }
      #endif
      attachments = AttachmentStore(record: record)
      projects = ProjectStore(record: record)
      #if DEBUG
        if seededServer != nil, ProcessInfo.processInfo.arguments.contains("-whelk-seed-board") {
          seedBoard()
        }
      #endif
      presets = PresetStore(record: record)
      mentionGrants = MentionGrantStore(record: record)
      presetRepair = PresetStampRepair.run(
        presets: presets.presets, save: presets.save, repairedStamp: repairedStamp(of:))
      unrepairedConversations = opened.unrepaired
      adoptLegacyAgentServers()
      adoptPairedHubTokens()
      SharedInbox.sweep()
      attachToArmedSessions()
      syncScheduler.refresh()
    } catch {
      let refusal = error as? RecordOpenError
      databaseFailure = DatabaseOpenFailure(
        path: Self.databasePath,
        reason: refusal?.userMessage,
        underlying: String(describing: error),
        offersNewRecord: refusal?.offersNewRecord ?? false
      )
      let fallback = Self.throwawayRecord()
      conversations = ConversationStore(record: fallback, projector: RustProjector())
      servers = ServerStore(record: fallback, secrets: KeychainSecretStore())
      catalog = ModelCatalog(serverStore: servers)
      attachments = AttachmentStore(record: fallback)
      projects = ProjectStore(record: fallback)
      presets = PresetStore(record: fallback)
      mentionGrants = MentionGrantStore(record: fallback)
    }
  }

  #if DEBUG
    private func seedLongConversation() {
      guard let messages = seededServer?.longConversation else { return }
      do {
        guard let server = try servers.chatServers().first else {
          fatalError("-whelk-seed-long-conversation needs -whelk-seed-server to write a server")
        }
        try Self.seedLongConversation(messages: messages, server: server, in: conversations)
      } catch {
        fatalError("-whelk-seed-long-conversation could not write the log: \(error)")
      }
    }

    private static func seedLongConversation(
      messages: Int, server: ServerConfig, in store: ConversationStore
    ) throws {
      let conversation = try store.createConversation(
        title: "Long conversation", serverID: server.id, modelID: server.defaultModel)
      let paragraph = String(repeating: "The record keeps every word of this reply. ", count: 12)
      var events: [SessionEvent] = []
      events.reserveCapacity(messages * 4)
      for index in 0..<messages {
        let message = MessageID("seed-\(index)")
        events.append(
          .messageStart(
            MessageStart(messageID: message, role: index.isMultiple(of: 2) ? .user : .assistant)))
        events.append(.messageDelta(MessageDelta(messageID: message, text: paragraph)))
        events.append(.messageEnd(MessageEnd(messageID: message, stopReason: .natural)))
        if !index.isMultiple(of: 2) { events.append(.done(Done())) }
      }
      try store.appendBatch(events, to: conversation.id)
    }
  #endif

  static func discardRecord() {
    guard let path = databasePath else { return }
    for file in [path] + WhelkRecord.companionPaths(for: path) {
      try? FileManager.default.removeItem(atPath: file)
    }
    try? KeychainSecretStore().setSecret(nil, for: DatabaseKey.account)
  }

  static var databasePath: String? {
    guard
      let support = try? FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: false
      )
    else { return nil }
    return support.appending(path: "Whelk", directoryHint: .isDirectory)
      .appending(path: "whelk.sqlite").path
  }

  func runner(for conversationID: ConversationID) -> SessionRunner {
    if let existing = runners[conversationID] {
      return existing
    }
    let runner = SessionRunner(store: conversations)
    runners[conversationID] = runner
    return runner
  }

  @ObservationIgnored private var composerDrafts: [ConversationID: ComposerDraft] = [:]
  @ObservationIgnored private var transcripts: [ConversationID: TranscriptState] = [:]
  @ObservationIgnored private var readers: [ConversationID: Task<Void, Never>] = [:]
  @ObservationIgnored private var readerTokens: [ConversationID: Int] = [:]
  @ObservationIgnored private var nextReaderToken = 0
  @ObservationIgnored private var readerOrder: [ConversationID] = []
  @ObservationIgnored private var seatRenewInFlight = false
  private static let readerLimit = 4
  private(set) var transcriptRevision = 0

  private(set) var unreadableConversation: ConversationID?

  func transcript(for conversationID: ConversationID) -> TranscriptState {
    transcripts[conversationID] ?? TranscriptState()
  }

  func hasTranscript(for conversationID: ConversationID) -> Bool {
    transcripts[conversationID] != nil
  }

  @ObservationIgnored private var liveTranscripts: [ConversationID: LiveTranscript] = [:]
  @ObservationIgnored private var liveTranscriptUses: [ConversationID: Int] = [:]

  private func holdLiveTranscript(_ conversationID: ConversationID) -> LiveTranscript {
    liveTranscriptUses[conversationID, default: 0] += 1
    if let live = liveTranscripts[conversationID] { return live }
    let live = conversations.liveTranscript(for: conversationID)
    liveTranscripts[conversationID] = live
    return live
  }

  private func releaseLiveTranscript(_ conversationID: ConversationID) {
    guard let uses = liveTranscriptUses[conversationID] else { return }
    guard uses <= 1 else {
      liveTranscriptUses[conversationID] = uses - 1
      return
    }
    liveTranscriptUses[conversationID] = nil
    liveTranscripts[conversationID] = nil
  }

  func currentTranscript(for conversationID: ConversationID) async throws -> TranscriptState {
    try await (liveTranscripts[conversationID] ?? conversations.liveTranscript(for: conversationID))
      .now()
  }

  func composerDraft(for conversationID: ConversationID) -> ComposerDraft {
    if let existing = composerDrafts[conversationID] { return existing }
    let draft = ComposerDraft()
    composerDrafts[conversationID] = draft
    return draft
  }

  func readTranscript(of conversationID: ConversationID) {
    readerOrder.removeAll { $0 == conversationID }
    readerOrder.append(conversationID)
    while readerOrder.count > Self.readerLimit, let oldest = readerOrder.first {
      readerOrder.removeFirst()
      stopReading(oldest)
    }
    guard readers[conversationID] == nil else { return }
    nextReaderToken += 1
    let token = nextReaderToken
    readerTokens[conversationID] = token
    if unreadableConversation == conversationID {
      unreadableConversation = nil
    }
    beginSpeedInterval(SpeedSignposts.openConversation, for: conversationID, in: &openSignposts)
    let live = holdLiveTranscript(conversationID)
    readers[conversationID] = Task { @MainActor in
      let stream = live.updates()
      do {
        for try await state in stream {
          guard self.readerTokens[conversationID] == token else { return }
          if self.drawnConversation == conversationID {
            self.beginSpeedInterval(
              SpeedSignposts.flushToFrame, for: conversationID, in: &self.flushSignposts)
          }
          self.transcripts[conversationID] = state
          self.transcriptRevision += 1
        }
      } catch {
        guard self.readerTokens[conversationID] == token else { return }
        self.unreadableConversation = conversationID
      }
    }
  }

  @ObservationIgnored private var openSignposts: [ConversationID: OSSignpostIntervalState] = [:]
  @ObservationIgnored private var flushSignposts: [ConversationID: OSSignpostIntervalState] = [:]
  @ObservationIgnored private var drawnConversation: ConversationID?

  private func beginSpeedInterval(
    _ name: StaticString, for conversationID: ConversationID,
    in open: inout [ConversationID: OSSignpostIntervalState]
  ) {
    guard open[conversationID] == nil else { return }
    open[conversationID] = SpeedSignposts.signposter.beginInterval(name)
  }

  func transcriptDrawn(_ conversationID: ConversationID) {
    guard transcripts[conversationID] != nil else { return }
    drawnConversation = conversationID
    if let state = openSignposts.removeValue(forKey: conversationID) {
      SpeedSignposts.signposter.endInterval(SpeedSignposts.openConversation, state)
    }
    if let state = flushSignposts.removeValue(forKey: conversationID) {
      SpeedSignposts.signposter.endInterval(SpeedSignposts.flushToFrame, state)
    }
  }

  func stopReading(_ conversationID: ConversationID) {
    openSignposts[conversationID] = nil
    flushSignposts[conversationID] = nil
    if drawnConversation == conversationID { drawnConversation = nil }
    if let reader = readers.removeValue(forKey: conversationID) {
      reader.cancel()
      releaseLiveTranscript(conversationID)
    }
    readerTokens[conversationID] = nil
    transcripts[conversationID] = nil
    readerOrder.removeAll { $0 == conversationID }
    if unreadableConversation == conversationID { unreadableConversation = nil }
    transcriptRevision += 1
  }

  private(set) var activeTurnModels: [ConversationID: String] = [:]
  private(set) var waitingForConnectivity: Set<ConversationID> = []
  private(set) var reconnecting: [ConversationID: Int] = [:]

  func activeTurnModel(for conversationID: ConversationID) -> String? {
    activeTurnModels[conversationID]
  }

  func activeAgentState(for conversationID: ConversationID) -> (running: Bool, needsApproval: Bool)
  {
    let live = try? conversations.liveTurnState(for: conversationID)
    let running = activeTurnModels[conversationID] != nil || live?.running == true
    return (running, live?.needsApproval ?? false)
  }

  func isWaitingForConnectivity(_ conversationID: ConversationID) -> Bool {
    waitingForConnectivity.contains(conversationID)
  }

  func reconnectAttempt(_ conversationID: ConversationID) -> Int? {
    reconnecting[conversationID]
  }

  private(set) var newChatCommand = 0
  private(set) var newWorkCommand = 0
  func requestNewChat() { newChatCommand &+= 1 }
  func requestNewWorkSession() { newWorkCommand &+= 1 }

  private(set) var openBesideCommand = 0
  func requestOpenBeside() { openBesideCommand &+= 1 }

  private(set) var waitingForYouCommand = 0
  func openWaitingForYou() { waitingForYouCommand &+= 1 }

  private(set) var conversationToOpen: ConversationID?
  func openConversation(_ id: ConversationID) { conversationToOpen = id }
  func consumeConversationToOpen() -> ConversationID? {
    defer { conversationToOpen = nil }
    return conversationToOpen
  }

  var quickChatShortcutTaken = false

  private(set) var settingsCommand = 0
  private(set) var settingsSectionToOpen: LinkSettingsSection?
  func consumeSettingsSectionToOpen() -> LinkSettingsSection? {
    defer { settingsSectionToOpen = nil }
    return settingsSectionToOpen
  }

  func startConversation(from preset: PresetRecord) {
    if preset.serverID != nil || preset.modelID != nil {
      do {
        let servers = (try? servers.chatServers()) ?? []
        let pinned = preset.serverID.flatMap { id in servers.first { $0.id == id }?.id }
        let record = try conversations.createConversation(
          title: preset.name.isEmpty ? nil : preset.name,
          serverID: pinned,
          modelID: preset.modelID,
          systemPrompt: preset.systemPrompt.isEmpty ? nil : preset.systemPrompt,
          presetConnectorIDs: preset.connectorIDs
        )
        openConversation(record.id)
      } catch {
        assertionFailure("creating a conversation from a preset failed: \(error)")
      }
      return
    }
    Task { @MainActor in
      guard
        let record = await openingConversation(
          title: preset.name.isEmpty ? nil : preset.name,
          systemPrompt: preset.systemPrompt.isEmpty ? nil : preset.systemPrompt,
          presetConnectorIDs: preset.connectorIDs
        )
      else { return }
      openConversation(record.id)
    }
  }

  func open(_ link: WhelkLink) {
    switch link {
    case .newChat(let text):
      openNewChat(text: text)
    case .conversation(let raw):
      let id = ConversationID(raw)
      guard (try? conversations.conversation(id: id)) != nil else { return }
      openConversation(id)
    case .settings(let section):
      settingsSectionToOpen = section
      settingsCommand &+= 1
    }
  }

  /// The chat servers this device can actually use: an on-device model, or a
  /// server that holds a credential (an API key, or a seat lease for a hub). A
  /// tokenless hub left by a failed pairing is not usable, so it never becomes a
  /// silent dead end. Reachability and a ready model are refined by a probe.
  func usableChatServers() -> [ServerConfig] {
    let list = (try? servers.chatServers()) ?? []
    return list.filter { config in
      guard hasChatCredential(for: config) else { return false }
      if config.kind == .onDevice { return true }
      if let verdict = chatReadiness[config.id] { return verdict.usable }
      return true
    }
  }

  /// The chat servers that hold a credential, before the reachability probe.
  /// A new chat opens for these, so a person drafts a message while a server is
  /// offline. Selection still prefers usableChatServers. Pairing opens only when
  /// no server holds a credential, which keeps the no-dead-end rule.
  func credentialedChatServers() -> [ServerConfig] {
    let list = (try? servers.chatServers()) ?? []
    return list.filter { hasChatCredential(for: $0) }
  }

  private func hasChatCredential(for config: ServerConfig) -> Bool {
    switch config.kind {
    case .onDevice: return true
    case .whelkHub: return config.hasAPIKey || hubBearer(forHost: config.baseURL) != nil
    case .openAICompat, .anthropic: return true
    case .opencode, .pi, .acpDsh: return false
    }
  }

  /// The latest readiness verdict per server, from the shared whelk-core
  /// classifier. Empty until the first probe; refreshChatReadiness fills it.
  private(set) var chatReadiness: [ServerID: ServerReadiness] = [:]

  /// Probe each chat server and store the shared verdict, so selection drops a
  /// server that cannot answer. Safe to call on launch and after a server change.
  func refreshChatReadiness() async {
    let list = (try? servers.chatServers()) ?? []
    for config in list {
      chatReadiness[config.id] = await readiness(for: config)
    }
  }

  private func readiness(for config: ServerConfig) async -> ServerReadiness {
    let token = hubBearer(forHost: config.baseURL) ?? ((try? servers.apiKey(for: config.id)) ?? nil)
    let hasCredential = hasChatCredential(for: config)
    switch config.kind {
    case .openAICompat, .anthropic:
      do {
        let count = try await servers.adapter(for: config).models().count
        return await ServerReadinessClient.check(
          kind: config.kind, baseURL: config.baseURL, token: token,
          hasCredential: hasCredential, modelCount: count, modelsReachable: true)
      } catch {
        return await ServerReadinessClient.check(
          kind: config.kind, baseURL: config.baseURL, token: token,
          hasCredential: hasCredential, modelsReachable: false)
      }
    default:
      return await ServerReadinessClient.check(
        kind: config.kind, baseURL: config.baseURL, token: token, hasCredential: hasCredential)
    }
  }

  private func openNewChat(text: String?) {
    let credentialed = credentialedChatServers()
    guard !credentialed.isEmpty else {
      openPairing(blob: "")
      return
    }
    let usable = usableChatServers()
    let route = ModelRouter.serverRoute(
      task: .general, servers: usable.isEmpty ? credentialed : usable)
    guard let record = try? conversations.createConversation(serverID: route?.serverID) else {
      return
    }
    if let text { presentStarter(text, for: record.id) }
    openConversation(record.id)
  }

  private(set) var pendingShareText: String?
  private(set) var pendingShareAttachments: [MessageAttachment] = []
  func openSharedText(_ text: String, attachments: [MessageAttachment] = []) {
    guard !text.isEmpty || !attachments.isEmpty else { return }
    guard !credentialedChatServers().isEmpty else {
      openPairing(blob: "")
      return
    }
    pendingShareText = text
    pendingShareAttachments = attachments
    requestNewChat()
  }
  func consumePendingShareText() -> String? {
    defer { pendingShareText = nil }
    return pendingShareText
  }
  func consumePendingShareAttachments() -> [MessageAttachment] {
    defer { pendingShareAttachments = [] }
    return pendingShareAttachments
  }

  static var firstRunExample: String {
    String(
      localized: "Explain what stays on this machine, and what leaves it.",
      comment: "The example prompt first run seeds into the composer, ready to send with one tap."
    )
  }

  private(set) var pendingStarter: (conversationID: ConversationID, text: String)?
  func presentStarter(_ text: String, for conversationID: ConversationID) {
    pendingStarter = (conversationID, text)
  }
  func consumePendingStarterText(for conversationID: ConversationID) -> String? {
    guard let pending = pendingStarter else { return nil }
    pendingStarter = nil
    return pending.conversationID == conversationID ? pending.text : nil
  }

  private(set) var pendingPairingBlob: String?
  func openPairing(blob: String) { pendingPairingBlob = blob }
  func consumePendingPairingBlob() -> String? {
    defer { pendingPairingBlob = nil }
    return pendingPairingBlob
  }

  private(set) var pendingSeatInvite: SeatInvite?
  func openSeatInvite(_ invite: SeatInvite) {
    guard URL(userEntered: invite.url) != nil else { return }
    pendingSeatInvite = invite
  }
  func consumePendingSeatInvite() -> SeatInvite? {
    defer { pendingSeatInvite = nil }
    return pendingSeatInvite
  }

  private(set) var pendingWatchLink: WatchLink?
  func openWatchLink(_ link: WatchLink) {
    pendingWatchLink = link
  }
  func consumePendingWatchLink() -> WatchLink? {
    defer { pendingWatchLink = nil }
    return pendingWatchLink
  }

  private var unreachableSince: [ServerID: Date] = [:]
  private let unreachableMemory: TimeInterval = 120
  private var warmServer: [ConversationID: ServerID] = [:]

  private(set) var failedOverTo: [ConversationID: String] = [:]

  private(set) var answeredUpstream: [ConversationID: UpstreamAnswer] = [:]

  private(set) var moveOfferDismissed = false
  func dismissMoveOffer() { moveOfferDismissed = true }

  private(set) var movedTurnTo: [ConversationID: String] = [:]
  private(set) var movedTurnBecause: [ConversationID: RoutingRefusal] = [:]

  func failoverNotice(for conversationID: ConversationID) -> String? {
    if let server = movedTurnTo[conversationID], let reason = movedTurnBecause[conversationID] {
      return Self.movedNotice(server: server, reason: reason)
    }
    return failedOverTo[conversationID].map {
      String(
        localized: "Answered by \($0). Your first choice wasn't reachable.",
        comment:
          "Shown under a reply when the first server failed and another answered. The placeholder is the server name."
      )
    }
  }

  nonisolated static func movedNotice(server: String, reason: RoutingRefusal) -> String {
    switch reason {
    case .onDeviceTooLong:
      return String(
        localized: "Answered by \(server). This turn is longer than the on-device model takes.",
        comment:
          "Shown when a turn moved to a server because it was too long for the on-device model."
      )
    case .onDeviceNotDownloaded:
      return String(
        localized: "Answered by \(server). The on-device model hasn't downloaded yet.",
        comment:
          "Shown when a turn moved to a server because the on-device model is still downloading."
      )
    case .onDeviceUnsupported:
      return String(
        localized: "Answered by \(server). The on-device model isn't available.",
        comment: "Shown when a turn moved to a server because the on-device model cannot run here."
      )
    case .noServer:
      return String(
        localized: "Answered by \(server).",
        comment: "Shown when a turn ran on a server without one having been chosen."
      )
    }
  }

  private func failoverCandidates(
    preferred: ServerConfig,
    requestedModel: String,
    in conversationID: ConversationID
  ) throws -> [FailoverChatSession.Candidate] {
    // A Whelk Server fails over among its own upstreams, in the order the
    // operator set; the client walking other rows past it would bypass
    // the proxy, its routes and its audit.
    if preferred.kind == .whelkHub {
      return [
        FailoverChatSession.Candidate(
          serverID: preferred.id,
          serverName: preferred.name,
          model: requestedModel,
          session: try adapter(for: preferred, reporting: conversationID)
        )
      ]
    }
    let all = try servers.chatServers()
    let warmID = warmServer[conversationID]
    let others =
      all
      .filter { $0.id != preferred.id }
      .filter { $0.kind != .whelkHub }
      .filter { $0.kind.isCloud == preferred.kind.isCloud }
      .filter { candidate in
        guard candidate.kind == .whelkHub, !preferred.kind.isCloud else { return true }
        return !candidate.cachedModels.contains { $0.resolvedExposure == .cloud }
      }
      .sorted { lhs, rhs in
        let lhsKey = healthRank(lhs) * 2 + (lhs.id == warmID ? 0 : 1)
        let rhsKey = healthRank(rhs) * 2 + (rhs.id == warmID ? 0 : 1)
        return lhsKey < rhsKey
      }
    return try ([preferred] + others).map { server in
      FailoverChatSession.Candidate(
        serverID: server.id,
        serverName: server.name,
        model: server.id == preferred.id
          ? requestedModel
          : (server.defaultModel ?? server.cachedModels.first?.id ?? requestedModel),
        session: try adapter(for: server, reporting: conversationID)
      )
    }
  }

  private func healthRank(_ server: ServerConfig) -> Int {
    guard let failedAt = unreachableSince[server.id] else { return 0 }
    return Date().timeIntervalSince(failedAt) < unreachableMemory ? 1 : 0
  }

  private func adapter(
    for server: ServerConfig,
    reporting conversationID: ConversationID
  ) throws -> any InferenceAdapter {
    var adapter: any InferenceAdapter =
      server.kind == .onDevice
      ? FoundationModelsChatSession()
      : try servers.adapter(for: server)
    adapter.onTransportStatus = { [weak self] status in
      Task { @MainActor [weak self] in
        guard let self else { return }
        switch status {
        case .waitingForConnectivity:
          if activeTurnModels[conversationID] != nil {
            waitingForConnectivity.insert(conversationID)
          }
        case .streaming:
          waitingForConnectivity.remove(conversationID)
          reconnecting[conversationID] = nil
        case .reconnecting(let attempt):
          if activeTurnModels[conversationID] != nil {
            reconnecting[conversationID] = attempt
          }
        }
      }
    }
    if var compat = adapter as? OpenAICompatAdapter {
      compat.conversationID = conversationID.rawValue
      compat.onUpstreamAnswered = { [weak self] answer in
        Task { @MainActor [weak self] in
          self?.answeredUpstream[conversationID] = answer
        }
      }
      adapter = compat
    }
    return adapter
  }

  func adoptLegacyAgentServers() {
    let defaults = UserDefaults.standard
    guard !defaults.bool(forKey: SettingsKeys.adoptedAgentServers) else { return }
    let text = { (key: String) in defaults.string(forKey: key) ?? "" }
    try? servers.adoptLegacyAgentServer(
      kind: .opencode,
      urlText: text(SettingsKeys.agentServerURL),
      name: ServerKind.opencode.displayName,
      defaultModel: defaults.string(forKey: SettingsKeys.agentModel).flatMap {
        $0.isEmpty ? nil : $0
      }
    )
    try? servers.adoptLegacyAgentServer(
      kind: .whelkHub,
      urlText: text(SettingsKeys.hubServerURL),
      name: ServerKind.whelkHub.displayName
    )
    try? servers.adoptLegacyAgentServer(
      kind: .pi,
      urlText: text(SettingsKeys.piHostURL),
      name: ServerKind.pi.displayName,
      workspace: defaults.string(forKey: SettingsKeys.piWorkspace).flatMap {
        $0.isEmpty ? nil : $0
      }
    )
    defaults.set(true, forKey: SettingsKeys.adoptedAgentServers)
  }

  func adoptPairedHubTokens() {
    let defaults = UserDefaults.standard
    guard !defaults.bool(forKey: SettingsKeys.adoptedHubRowTokens) else { return }
    defer { defaults.set(true, forKey: SettingsKeys.adoptedHubRowTokens) }

    guard let rows = try? servers.servers() else { return }
    for row in rows where row.kind == .whelkHub {
      let existing = (try? servers.apiKey(for: row.id)) ?? nil
      guard existing?.isEmpty ?? true else { continue }
      guard let token = agentToken(forHost: row.baseURL), !token.isEmpty else { continue }
      try? servers.save(row, apiKey: token)
    }
  }

  @discardableResult
  func addOnDeviceModel() throws -> ServerConfig {
    if let existing = try servers.servers().first(where: { $0.kind == .onDevice }) {
      return existing
    }
    let config = OnDeviceModel.serverConfig()
    try servers.save(config)
    return config
  }

  func runTurn(
    _ request: ChatRequest,
    in conversationID: ConversationID,
    server: ServerConfig,
    options: SessionRunner.TurnOptions
  ) async throws {
    try await run(try place(request, on: server), in: conversationID, options: options)
  }

  func run(
    _ placed: PlacedTurn,
    in conversationID: ConversationID,
    options: SessionRunner.TurnOptions
  ) async throws {
    guard activeTurnModels[conversationID] == nil else {
      throw SessionRunner.RunnerError.busy
    }
    if case .run(let server, _, _) = placed, let refusal = cloudRefusal(for: server) {
      throw refusal
    }
    defer { Task { await drainChatFollowUps(in: conversationID) } }
    failedOverTo[conversationID] = nil
    movedTurnTo[conversationID] = nil
    movedTurnBecause[conversationID] = nil
    answeredUpstream[conversationID] = nil

    switch placed {
    case .refuse(let reason):
      var events: [SessionEvent] = []
      if let text = options.userText {
        events +=
          [
            .messageStart(
              MessageStart(
                messageID: options.userMessageID, role: .user, supersedes: options.userSupersedes
              )),
            .messageDelta(MessageDelta(messageID: options.userMessageID, text: text)),
            .messageEnd(MessageEnd(messageID: options.userMessageID, stopReason: .natural)),
          ]
          + options.mentionSnapshots.map { snapshot in
            var stamped = snapshot
            stamped.messageID = options.userMessageID
            return SessionEvent.contextSnapshot(stamped)
          }
      }
      events += [.error(.unroutable(reason)), .done(Done())]
      try? conversations.appendBatch(events, to: conversationID)
      return
    case .run(let server, let request, let movedBecause):
      if let movedBecause {
        movedTurnBecause[conversationID] = movedBecause
        movedTurnTo[conversationID] = server.name
      }
      return try await runPlacedTurn(request, in: conversationID, server: server, options: options)
    }
  }

  enum PlacedTurn {
    case run(ServerConfig, ChatRequest, RoutingRefusal?)
    case refuse(ErrorReason)
  }

  func place(_ request: ChatRequest, on server: ServerConfig) throws -> PlacedTurn {
    try place(request, roster: try roster(with: server), server: server.id, model: request.model)
  }

  func placeAutomatic(_ request: ChatRequest, task: RouterTask) throws -> PlacedTurn {
    try place(
      request, roster: try servers.servers().filter { allowsServer($0) }, task: task)
  }

  private func roster(with server: ServerConfig) throws -> [ServerConfig] {
    let roster = try servers.servers()
    return roster.contains { $0.id == server.id } ? roster : roster + [server]
  }

  func conversationRoute(server: ServerID?, model: String?) -> (
    server: ServerConfig, model: String
  )? {
    let roster = (try? servers.chatServers()) ?? []
    let selected = selectTurn(
      routing: TurnRouting(
        preference: .automatic,
        automatic: false,
        task: .general,
        rules: [],
        roster: roster.map(\.rosterServer),
        serverId: server?.rawValue,
        model: model,
        lastUsedModel: UserDefaults.standard.string(forKey: SettingsKeys.lastUsedModelID),
        onDeviceModel: nil,
        onDeviceAvailability: .unsupported
      )
    )
    guard let selected, let row = roster.first(where: { $0.id.rawValue == selected.serverId })
    else { return nil }
    return (row, selected.model)
  }

  private func place(
    _ request: ChatRequest,
    roster: [ServerConfig],
    task: RouterTask? = nil,
    server: ServerID? = nil,
    model: String? = nil
  ) throws -> PlacedTurn {
    let defaults = UserDefaults.standard
    let placement = routeTurn(
      routing: TurnRouting(
        preference: routingPreferenceFromStored(
          value: defaults.string(forKey: SettingsKeys.routingPreference)),
        automatic: task != nil,
        task: task ?? .general,
        rules: decodeRoutingRules(json: defaults.string(forKey: SettingsKeys.routingRules) ?? ""),
        roster: roster.map(\.rosterServer),
        serverId: server?.rawValue,
        model: model,
        lastUsedModel: defaults.string(forKey: SettingsKeys.lastUsedModelID),
        onDeviceModel: FoundationModelsChatSession.modelID,
        onDeviceAvailability: onDeviceAvailability(for: request)
      )
    )
    switch placement {
    case .refuse(let reason):
      return .refuse(reason.errorReason)
    case .run(let candidate, let movedBecause):
      guard let row = roster.first(where: { $0.id.rawValue == candidate.serverId }) else {
        return .refuse(.noServer)
      }
      var placed = request
      placed.model = candidate.model
      return .run(row, placed, movedBecause)
    }
  }

  private func onDeviceAvailability(for request: ChatRequest) -> Availability {
    guard OnDeviceModel.isAvailable else {
      return OnDeviceModel.isDownloading ? .notDownloaded : .unsupported
    }
    let characters =
      request.messages.reduce(0) { $0 + $1.content.count }
      + (request.systemPrompt?.count ?? 0)
    let fits = fitsOnDevice(
      characters: UInt32(characters),
      hasAttachments: request.messages.contains { !$0.attachments.isEmpty },
      acceptsImages: OnDeviceModel.acceptsImages,
      inputTokenLimit: OnDeviceModel.inputTokenLimit
    )
    return fits ? .available : .tooLongForThisTurn
  }

  private func runPlacedTurn(
    _ request: ChatRequest,
    in conversationID: ConversationID,
    server: ServerConfig,
    options: SessionRunner.TurnOptions
  ) async throws {
    let session = FailoverChatSession(
      candidates: try failoverCandidates(
        preferred: server,
        requestedModel: request.model,
        in: conversationID
      ),
      onUnreachable: { [weak self] serverID in
        Task { @MainActor [weak self] in
          self?.unreachableSince[serverID] = Date()
        }
      },
      onCommitted: { [weak self] candidate, skipped in
        Task { @MainActor [weak self] in
          guard let self else { return }
          unreachableSince[candidate.serverID] = nil
          warmServer[conversationID] = candidate.serverID
          if skipped > 0 {
            failedOverTo[conversationID] = candidate.serverName
            activeTurnModels[conversationID] = candidate.model
          }
        }
      }
    )

    let runner = runner(for: conversationID)
    activeTurnModels[conversationID] = request.model
    defer {
      activeTurnModels[conversationID] = nil
      waitingForConnectivity.remove(conversationID)
      reconnecting[conversationID] = nil
    }
    try await runner.run(request, in: conversationID, using: session, options: options)

    guard let turnError = (try? await currentTranscript(for: conversationID))?.turnError,
      turnError.code == .rateLimited
    else {
      return
    }
    let text =
      options.userText
      ?? request.messages.last(where: { $0.role == .user })?.content
    guard let text, !text.isEmpty else { return }
    var retryOptions = options
    retryOptions.userText = nil
    queue(
      text,
      in: conversationID,
      reason: .rateLimit,
      notBefore: turnError.retryAfter.map { Date(timeIntervalSince1970: TimeInterval($0)) }
    ) { [weak self] in
      try await self?.runTurn(request, in: conversationID, server: server, options: retryOptions)
    }
  }

  private var queuedSenders: [QueueID: () async throws -> Void] = [:]
  private var queueTimers: [QueueID: Task<Void, Never>] = [:]

  private static let blindRetryDelay: Duration = .seconds(120)

  func queue(
    _ text: String,
    in conversationID: ConversationID,
    reason: QueueReason,
    notBefore: Date?,
    send: @escaping () async throws -> Void
  ) {
    let id = QueueID.generate()
    _ = try? conversations.append(
      .promptQueued(
        PromptQueued(
          queueID: id,
          text: text,
          reason: reason,
          notBefore: notBefore.map { Int($0.timeIntervalSince1970) }
        )
      ),
      to: conversationID
    )
    queuedSenders[id] = send
    queueTimers[id] = Task { @MainActor [weak self] in
      let wait =
        notBefore.map { Duration.seconds(max(0, $0.timeIntervalSinceNow)) }
        ?? Self.blindRetryDelay
      try? await Task.sleep(for: wait)
      guard !Task.isCancelled else { return }
      await self?.fireQueued(id, in: conversationID)
    }
  }

  func fireQueued(_ id: QueueID, in conversationID: ConversationID) async {
    queueTimers[id]?.cancel()
    queueTimers[id] = nil
    guard let send = queuedSenders.removeValue(forKey: id) else { return }
    _ = try? conversations.append(
      .promptDequeued(PromptDequeued(queueID: id, outcome: .sent)), to: conversationID
    )
    do {
      try await send()
    } catch SessionRunner.RunnerError.recordWriteFailed {
    } catch {
      _ = try? conversations.append(
        .promptDequeued(PromptDequeued(queueID: id, outcome: .failed)), to: conversationID
      )
    }
  }

  func cancelQueued(_ id: QueueID, in conversationID: ConversationID) {
    queueTimers[id]?.cancel()
    queueTimers[id] = nil
    queuedSenders[id] = nil
    _ = try? conversations.append(
      .promptDequeued(PromptDequeued(queueID: id, outcome: .cancelled)), to: conversationID
    )
  }

  func canAutoSend(_ id: QueueID) -> Bool {
    queuedSenders[id] != nil
  }

  var agentServerURL: URL? {
    UserDefaults.standard.string(forKey: SettingsKeys.agentServerURL)
      .flatMap { URL(userEntered: $0) }
  }

  func defaultAgentServer() -> ServerConfig? {
    (try? servers.defaultServer())?.takeIf { $0.kind.isAgentBackend }
  }

  func agentToken(forHost host: URL) -> String? {
    if let row = (try? servers.agentServers())?.first(where: {
      $0.baseURL.namesSameEndpoint(as: host)
    }), let key = try? servers.apiKey(for: row.id), !key.isEmpty {
      return key
    }
    guard let bound = try? agentSecret.load(),
      let paired = URL(userEntered: bound.host),
      paired.namesSameEndpoint(as: host)
    else { return nil }
    return bound.token
  }

  func hubServerID(forHost host: URL) -> String? {
    (try? servers.agentServers())?
      .first { $0.baseURL.namesSameEndpoint(as: host) }?.id.rawValue
  }

  func hubBearer(forHost host: URL) -> String? {
    let serverToken = agentToken(forHost: host)
    guard let serverID = hubServerID(forHost: host) else { return serverToken }
    return bearerForServer(
      serverId: serverID,
      serverToken: serverToken,
      seatServer: seatServer(from: seatStore),
      seatLease: (try? seatStore.lease()) ?? nil
    )
  }

  private func seatServer(from store: SeatStore) -> String? {
    if let stored = (try? store.server()) ?? nil { return stored }
    guard (try? store.lease()) ?? nil != nil,
      let issuer = (try? store.issuer()) ?? nil,
      let issuerURL = URL(string: issuer),
      let derived = hubServerID(forHost: issuerURL)
    else { return nil }
    try? store.setServer(derived)
    return derived
  }

  var teamPolicy: TeamPolicy {
    _ = policyRevision
    return policies.effectivePolicy()
  }

  var managedPolicy: ManagedPolicy? {
    _ = policyRevision
    return policies.managedPolicy()
  }

  var canEditServers: Bool { !teamPolicy.lockServers }

  func allowsServerKind(_ kind: ServerKind) -> Bool {
    policyAllowsServerKind(policy: teamPolicy, kind: kind.rawValue)
  }

  func allowsEndpoint(kind: ServerKind, url: URL) -> Bool {
    policyAllowsEndpoint(policy: teamPolicy, kind: kind.rawValue, baseUrl: url.absoluteString)
  }

  func allowsServer(_ server: ServerConfig) -> Bool {
    allowsEndpoint(kind: server.kind, url: server.baseURL)
  }

  func allowsConnector(_ id: String) -> Bool {
    policyAllowsConnector(policy: teamPolicy, connectorId: id)
  }

  func allowsRung(_ rung: ApprovalRung) -> Bool {
    policyAllowsRung(policy: teamPolicy, rung: rung)
  }

  func cappedRung(_ picked: ApprovalRung?) -> ApprovalRung? {
    let policy = teamPolicy
    guard picked != nil || policy.autonomyCeiling != nil else { return nil }
    return policyCapsRung(policy: policy, rung: picked ?? .standard)
  }

  func serverEditRefusal(kind: ServerKind, url: URL, existing: ServerConfig?) -> String? {
    if !canEditServers {
      return managedServerListNotice ?? policyLockedSentence
    }
    let unchanged = existing.map { $0.kind == kind && $0.baseURL == url } ?? false
    guard !unchanged, !allowsEndpoint(kind: kind, url: url) else { return nil }
    return cloudOffNotice
  }

  private var policyLockedSentence: String {
    String(
      localized:
        "These servers were set by a shared pairing code, so they can't be changed here. This is a shared setting rather than a lock: it keeps everyone pointed at the same machines.",
      comment:
        "Shown when a shared pairing code locks the server roster and does not say who set it."
    )
  }

  func cloudRefusal(for server: ServerConfig) -> CloudModelsOff? {
    guard !allowsServer(server) else { return nil }
    return CloudModelsOff(org: teamPolicy.setBy ?? "", server: server.name)
  }

  private var policyOrg: String? {
    guard let org = teamPolicy.setBy, !org.isEmpty else { return nil }
    return org
  }

  var managedServerListNotice: String? {
    guard let managed = managedPolicy, managed.policy.lockServers else { return nil }
    return String(
      localized: "\(managed.org) manages the server list, so it can't be changed here.",
      comment:
        "Shown next to the server list when an organization's managed policy locks it. The placeholder is the organization."
    )
  }

  var cloudOffNotice: String? {
    guard !allowsServerKind(.anthropic) else { return nil }
    return String(
      localized:
        "\(policyOrg ?? "") turned off cloud models, so cloud servers can't be used here.",
      comment:
        "Shown next to the server choices when an organization's managed policy turns off cloud models. The placeholder is the organization."
    )
  }

  var connectorNotice: String? {
    guard teamPolicy.connectorAllowlist != nil, let org = policyOrg else { return nil }
    return String(
      localized: "\(org) allows only some connectors. The others stay off.",
      comment:
        "Shown above the connector list when a policy allows only some connectors. The placeholder is the organization."
    )
  }

  var autonomyNotice: String? {
    guard teamPolicy.autonomyCeiling != nil else { return nil }
    return String(
      localized:
        "\(policyOrg ?? "") limits what the agent can do without asking, so looser approval settings are off.",
      comment:
        "Shown next to the approval picker when an organization's managed policy sets an autonomy ceiling. The placeholder is the organization."
    )
  }

  var retentionNotice: String? {
    guard let days = teamPolicy.retentionDays else { return nil }
    return String(
      localized:
        "\(policyOrg ?? "") keeps conversations for \(Int(days)) days. Older conversations are deleted from this device.",
      comment:
        "Shown in Settings when an organization's managed policy sets a retention window. The first value is the organization, the second the number of days."
    )
  }

  struct CloudModelsOff: Error, Equatable {
    let org: String
    let server: String

    var userMessage: String {
      String(
        localized:
          "\(org) turned off cloud models, so this chat can't be sent to \(server). Pick a server on your own network.",
        comment:
          "Shown when a managed policy turned off cloud models and a chat was sent to a cloud server. The first value is the organization, the second the server's name."
      )
    }
  }

  func whelkServer() -> (url: URL, token: String?)? {
    guard let row = (try? servers.agentServers())?.first(where: { $0.kind == .whelkHub })
    else { return nil }
    let token = (try? servers.apiKey(for: row.id)) ?? nil
    return (row.baseURL, token)
  }

  func issuingServer(store: SeatStore = SeatStore()) -> (url: URL, token: String?)? {
    guard let issuer = (try? store.issuer()) ?? nil else {
      return whelkServer()
    }
    guard let url = URL(string: issuer) else {
      return nil
    }
    guard
      let row = (try? servers.agentServers())?
        .first(where: { $0.baseURL.namesSameEndpoint(as: url) })
    else {
      return nil
    }
    return (row.baseURL, (try? servers.apiKey(for: row.id)) ?? nil)
  }

  func renewSeatIfHeld() async {
    guard !seatRenewInFlight else { return }
    seatRenewInFlight = true
    defer { seatRenewInFlight = false }
    let store = seatStore
    let clock = SeatClock()
    guard let deviceKey = (try? store.deviceKey()) ?? nil,
      let lease = (try? store.lease()) ?? nil,
      let server = issuingServer(store: store)
    else { return }
    let now = Int64(Date().timeIntervalSince1970)
    let highWater = clock.highWater()
    clock.store(seatHighWaterAfter(now: now, highestSeen: highWater))
    guard
      case .valid(let seat) = checkRosterSeat(
        leaseToken: lease, serverDevicePublicKeyHex: deviceKey, now: now, highestSeen: highWater)
    else { return }
    guard
      let renewed = try? await SeatClient.renew(
        baseURL: server.url, sub: seat.lease.sub, token: lease)
    else { return }
    try? store.setIssuer(server.url.absoluteString)
    try? store.setServer(hubServerID(forHost: server.url))
    try? store.setLease(renewed)
  }

  struct RosterApplyOutcome {
    let added: Int
    var presetsInstalled: Int = 0
  }

  @discardableResult
  func applyRoster(
    _ entries: [(url: URL, token: String?, name: String?, kind: ServerKind, workspace: String?)],
    policy: TeamPolicy? = nil,
    teamName: String? = nil,
    presets: [WhelkCore.SharedPreset] = []
  ) -> RosterApplyOutcome {
    if let policy {
      policies.setPolicyJSON(encodePolicy(policy: policy))
      policyRevision &+= 1
    }
    var added = 0
    for entry in entries where allowsEndpoint(kind: entry.kind, url: entry.url) {
      if entry.kind.isAgentBackend {
        guard
          saveAgentServer(
            kind: entry.kind,
            url: entry.url,
            name: entry.name,
            token: entry.token,
            workspace: entry.workspace,
            matchingAddress: true
          )
        else { continue }
        added += 1
        continue
      }
      let existing = (try? servers.servers())?.first { $0.baseURL == entry.url }
      var config =
        existing
        ?? ServerConfig(
          name: entry.name ?? entry.kind.displayName,
          baseURL: entry.url,
          kind: entry.kind,
          sharedFrom: teamName
        )
      config.baseURL = entry.url
      if existing == nil, let name = entry.name, !name.isEmpty { config.name = name }
      let key: String?? = entry.token.map { Optional($0) }
      guard (try? servers.save(config, apiKey: key)) != nil else { continue }
      added += 1
    }
    return RosterApplyOutcome(
      added: added,
      presetsInstalled: installPresets(presets)
    )
  }

  private func installPresets(_ shared: [WhelkCore.SharedPreset]) -> Int {
    var installed = 0
    for preset in shared {
      let record = WhelkKit.SharedPreset(
        version: Int(preset.version),
        name: preset.name,
        systemPrompt: preset.systemPrompt,
        modelID: preset.modelId,
        connectorIDs: preset.connectorIds,
        author: preset.author,
        exportedAt: Date(timeIntervalSince1970: TimeInterval(preset.exportedAt)),
        origin: preset.origin,
        fingerprint: preset.fingerprint,
        signedBy: preset.signedBy,
        signature: preset.signature
      )
      if (try? presets.importPreset(repairingStamp(record), arrivedAs: PresetArrival.team)) != nil {
        installed += 1
      }
    }
    return installed
  }

  @discardableResult
  func saveAgentServer(
    kind: ServerKind,
    url: URL,
    name: String? = nil,
    token: String? = nil,
    workspace: String? = nil,
    matchingAddress: Bool = false
  ) -> Bool {
    let existing = (try? servers.servers())?.first {
      matchingAddress ? ($0.kind == kind && $0.baseURL == url) : $0.kind == kind
    }
    var config = existing ?? ServerConfig(name: kind.displayName, baseURL: url, kind: kind)
    config.baseURL = url
    if existing == nil, let name, !name.isEmpty { config.name = name }
    let held = config.workspace?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if held.isEmpty, let offered = workspace?.trimmingCharacters(in: .whitespacesAndNewlines),
      !offered.isEmpty
    {
      config.workspace = offered
    }
    let key: String?? = token.map { Optional($0) }
    return (try? servers.save(config, apiKey: key)) != nil
  }

  func setServerWorkspace(_ path: String, for id: ServerID) -> Bool {
    guard var config = (try? servers.servers())?.first(where: { $0.id == id }) else { return false }
    let trimmed = path.trimmingCharacters(in: .whitespacesAndNewlines)
    config.workspace = trimmed.isEmpty ? nil : trimmed
    return (try? servers.save(config)) != nil
  }

  func agentBaseURL(for conversationID: ConversationID) -> URL? {
    let host = (try? conversations.conversation(id: conversationID))?.agentHost
    guard let host, !host.trimmingCharacters(in: .whitespaces).isEmpty else {
      // The roster's Whelk Server, never the legacy key: a row that was
      // deleted must not keep receiving turns.
      return defaultAgentServer()?.baseURL
    }
    return URL(userEntered: host)
  }

  var agentModel: String {
    UserDefaults.standard.string(forKey: SettingsKeys.agentModel) ?? ""
  }

  func systemPrompt(for conversationID: ConversationID) -> String? {
    let record = try? conversations.conversation(id: conversationID)
    let projectID = record?.projectId
    return composeSystemPrompt(
      parts: systemPromptParts(
        conversation: record?.systemPrompt,
        appDefault: UserDefaults.standard.string(forKey: SettingsKeys.defaultSystemPrompt) ?? "",
        project: projectID.flatMap { try? projects.project(id: $0) },
        files: projectID.flatMap { try? projects.files(for: $0) } ?? []
      ))
  }

  func agentModel(forHost host: URL) -> String {
    let pinned = (try? servers.agentServers())?
      .first { $0.baseURL.absoluteString == host.absoluteString }?
      .defaultModel
    if let pinned, !pinned.isEmpty { return pinned }
    return agentModel
  }

  enum AgentError: Error {
    case noAgentServer
    case noPiHost
    case turnNotRunning
    case turnInProgress
  }

  private(set) var agentNotices: [ConversationID: String] = [:]
  private var steerTasks: [ConversationID: [Task<Void, Never>]] = [:]
  var followUpSends: Set<ConversationID> = []

  private var activePiAdapters: [ConversationID: PiAdapter] = [:]

  func noteImagesWithheld(in conversationID: ConversationID) {
    agentNotices[conversationID] = String(
      localized:
        "The model of this session takes text only, so the images were not sent. Pick a model that takes images with /model, or describe the picture.",
      comment: "Shown when the model of an armed Work session does not take images.")
  }

  func setAgentModel(_ model: String, for conversationID: ConversationID) async throws {
    guard let record = try conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { throw AgentError.noAgentServer }
    try await WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    ).setModel(model)
  }

  func clearAgentNotice(for conversationID: ConversationID) {
    agentNotices[conversationID] = nil
  }

  func arm(
    conversation: ConversationID,
    harness: AgentHarness,
    host: URL,
    workspace: String?,
    seed: String?,
    modelEndpoint: String? = nil,
    model: String? = nil,
    mcpServers: [String] = [],
    policy: ApprovalRung? = nil,
    git: HubGitSource? = nil
  ) async throws {
    guard try conversations.conversation(id: conversation) != nil else {
      throw AgentError.noAgentServer
    }
    let instructions = systemPrompt(for: conversation)
    let skills = SessionCapabilities.skills(for: conversation)

    let sessionID: String
    let resolvedWorkspace: String?
    switch harness {
    case .opencode:
      let info = try await OpenCodeAdapter.createSession(
        baseURL: host, token: agentToken(forHost: host))
      sessionID = info.id
      resolvedWorkspace = workspace ?? info.directory
    case .pi:
      sessionID = UUID().uuidString
      resolvedWorkspace = workspace
    case .whelkHub:
      let info = try await WhelkHubAdapter.createSession(
        baseURL: host,
        workspace: workspace ?? "",
        modelEndpoint: modelEndpoint ?? "",
        model: model ?? agentModel(forHost: host),
        systemPrompt: instructions,
        mcpServers: mcpServers,
        skills: skills,
        policy: cappedRung(policy),
        git: git,
        token: hubBearer(forHost: host),
        member: agentToken(forHost: host)
      )
      sessionID = info.sessionID
      resolvedWorkspace = workspace
    case .acpDsh:
      let info = try await WhelkHubAdapter.createSession(
        baseURL: host,
        workspace: workspace ?? "",
        modelEndpoint: modelEndpoint ?? "",
        model: model ?? agentModel(forHost: host),
        systemPrompt: instructions,
        token: hubBearer(forHost: host),
        member: agentToken(forHost: host),
        path: "session/dsh"
      )
      sessionID = info.sessionID
      resolvedWorkspace = workspace
    }

    let seedText = seed?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let willSeed = !seedText.isEmpty

    try conversations.appendBatch(
      [
        .agentBoundary(
          AgentBoundary(
            armed: true,
            harness: harness.rawValue,
            host: host.absoluteString,
            workspace: resolvedWorkspace,
            sessionId: sessionID,
            seededFromTranscript: willSeed
          ))
      ],
      to: conversation,
      binding: AgentBindingChange(
        harness: harness, host: host.absoluteString, workspace: resolvedWorkspace,
        sessionID: sessionID)
    )
    attachToArmedSession(conversation)

    await applyPresetConnectors(to: conversation, harness: harness)
    if SessionCapabilities.memory(for: conversation) {
      try? await setAgentConnector(for: conversation, id: "memory", enabled: true)
    }

    if willSeed {
      Task { [weak self] in
        guard let self else { return }
        try? await self.runAgentTurn(
          ChatRequest(
            model: self.agentModel(forHost: host),
            messages: [ChatMessage(role: .user, content: seedText)]
          ),
          in: conversation,
          agentSessionID: sessionID,
          options: .init(userText: seedText)
        )
      }
    }
  }

  private func applyPresetConnectors(to conversation: ConversationID, harness: AgentHarness) async {
    guard harness == .whelkHub,
      let record = try? conversations.conversation(id: conversation),
      !record.presetConnectorIDs.isEmpty
    else {
      return
    }
    guard let catalog = try? await fetchAgentConnectors(for: conversation) else { return }
    let turnOn = presetConnectorsToEnable(
      wanted: record.presetConnectorIDs,
      catalog: catalog.map {
        PresetConnectorCandidate(id: $0.id, badged: $0.badged, enabled: $0.enabled)
      }
    )
    for id in turnOn {
      try? await setAgentConnector(for: conversation, id: id, enabled: true)
    }
  }

  func disarm(conversation: ConversationID) async throws {
    let streaming = (try? conversations.liveTurnState(for: conversation))?.running == true
    let reading = agentTails[conversation] != nil
    guard activeTurnModels[conversation] == nil, !(streaming && reading) else {
      throw AgentError.turnInProgress
    }
    detachFromArmedSession(conversation)
    try conversations.appendBatch(
      [.agentBoundary(AgentBoundary(armed: false))],
      to: conversation,
      binding: .disarmed
    )
  }

  @discardableResult
  /// The one way a conversation opens. The chat opens at once and never waits
  /// on the server. When the default Whelk Server has a workspace, the agent
  /// arms in the background and attaches in place; a slow or refusing arm
  /// leaves a working plain chat. A refusal the server explains is kept as the
  /// conversation's notice, so a wrong workspace is read once rather than
  /// producing plain chats forever; a server that did not answer stays silent,
  /// because a sleeping machine is not an error.
  func openingConversation(
    task: RouterTask = .general,
    projectID: ProjectID? = nil,
    title: String? = nil,
    systemPrompt: String? = nil,
    presetConnectorIDs: [String] = []
  ) async -> ConversationRecord? {
    let route = ModelRouter.serverRoute(
      task: task, servers: (try? servers.chatServers()) ?? [])
    guard
      let record = try? conversations.createConversation(
        title: title,
        serverID: route?.serverID,
        modelID: task == .general ? nil : route?.model,
        systemPrompt: systemPrompt,
        projectID: projectID,
        presetConnectorIDs: presetConnectorIDs)
    else { return nil }
    let projectWorkspace = projectID.flatMap { try? projects.project(id: $0) }?.workspace
    if let server = defaultAgentServer(), let harness = AgentHarness(kind: server.kind) {
      beginBackgroundArm(
        conversation: record.id, server: server, harness: harness, task: task,
        projectWorkspace: projectWorkspace, systemPrompt: systemPrompt)
    }
    return record
  }

  /// Arm an open chat in the background. The task is owned by the environment,
  /// keyed to the conversation, and cancelled when the conversation detaches or
  /// a new arm starts, so it never outlives its conversation. A failed arm
  /// leaves the plain chat: a refusal the server explains becomes the
  /// conversation's notice; an unreachable server stays silent, because a
  /// sleeping machine is not an error.
  private func beginBackgroundArm(
    conversation: ConversationID,
    server: ServerConfig,
    harness: AgentHarness,
    task: RouterTask,
    projectWorkspace: String?,
    systemPrompt: String?
  ) {
    armTasks[conversation]?.cancel()
    let workspace = Self.armWorkspace(project: projectWorkspace, server: server.workspace)
    let armModel = Self.armModel(for: task, on: server)
    let armPolicy = harness == .whelkHub ? SetupState.Approvals.saved().startingRung : nil
    armTasks[conversation] = Task { @MainActor in
      defer { armTasks[conversation] = nil }
      do {
        try await arm(
          conversation: conversation, harness: harness, host: server.baseURL,
          workspace: workspace, seed: nil, model: armModel, policy: armPolicy)
      } catch is CancellationError {
      } catch let error as AdapterError where error.errorCode != .network {
        agentNotices[conversation] = String(
          localized:
            "\(server.name) answered this as a chat. \(error.userMessage)",
          comment:
            "Shown on a conversation that answered as a chat because the server could not give it a workspace. The first value is the server's name, the second its own sentence."
        )
      } catch {
      }
    }
  }

  nonisolated static func armWorkspace(project: String?, server: String?) -> String? {
    [project, server]
      .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
      .first { !$0.isEmpty }
  }

  /// The model an armed conversation starts on. A Whelk Server's own route for
  /// the task when it lists one, the row's chosen default otherwise, and never
  /// whatever the server happened to list first.
  nonisolated static func armModel(for task: RouterTask, on server: ServerConfig) -> String? {
    let routed = serverRouteModel(task: task)
    if server.cachedModels.contains(where: { $0.id == routed }) {
      return routed
    }
    return server.defaultModel
  }

  func createArmedConversation(
    harness: AgentHarness,
    host: URL,
    workspace: String?,
    modelEndpoint: String? = nil,
    model: String? = nil,
    projectID: ProjectID? = nil,
    title: String? = nil,
    systemPrompt: String? = nil,
    presetConnectorIDs: [String] = [],
    mcpServers: [String] = [],
    policy: ApprovalRung? = nil,
    git: HubGitSource? = nil
  ) async throws -> ConversationRecord {
    let record = try conversations.createConversation(
      title: title, systemPrompt: systemPrompt, projectID: projectID,
      presetConnectorIDs: presetConnectorIDs)
    do {
      try await arm(
        conversation: record.id, harness: harness, host: host, workspace: workspace, seed: nil,
        modelEndpoint: modelEndpoint, model: model, mcpServers: mcpServers, policy: policy, git: git
      )
    } catch {
      try? conversations.deleteConversation(id: record.id)
      throw error
    }
    return try conversations.conversation(id: record.id) ?? record
  }

  func seedSummary(for conversationID: ConversationID) async -> String {
    guard let record = try? conversations.conversation(id: conversationID),
      let transcript = try? await currentTranscript(for: conversationID),
      !transcript.messages.isEmpty
    else {
      return ""
    }
    let title = record.title
    guard let body = try? conversations.exportMarkdown(for: conversationID, title: title),
      !body.isEmpty
    else {
      return ""
    }
    let list = (try? servers.chatServers()) ?? []
    let server =
      record.serverId.flatMap { id in list.first { $0.id == id } }
      ?? ModelRouter.preferredServer(among: list) ?? list.first
    let model = record.modelId ?? server?.defaultModel ?? server?.cachedModels.first?.id
    guard let server, allowsServer(server), let model,
      let adapter = try? servers.adapter(for: server)
    else {
      return body
    }
    return await ConversationSummarizer.summarize(
      transcriptMarkdown: body, model: model, using: adapter
    ) ?? body
  }

  private(set) var sessionDiffs: [ConversationID: [FileDiff]] = [:]

  private var piDiffsByFile: [ConversationID: [String: FileDiff]] = [:]

  private func accumulatePiDiff(_ diff: FileDiff, for conversationID: ConversationID) {
    var byFile = piDiffsByFile[conversationID] ?? [:]
    byFile[diff.file] = byFile[diff.file].map { PiFileDiff.merge($0, diff) } ?? diff
    piDiffsByFile[conversationID] = byFile
    sessionDiffs[conversationID] = Array(byFile.values)
  }

  private func piAdapter(for conversationID: ConversationID, agentSessionID: String) throws
    -> PiAdapter
  {
    guard let record = try? conversations.conversation(id: conversationID),
      let hostString = record.agentHost,
      let connection = PiConnection(urlString: hostString)
    else {
      throw AgentError.noPiHost
    }
    let secret = PiHostSecret()
    guard let pem = try? secret.privateKeyPEM(for: connection), !pem.isEmpty else {
      throw AgentError.noPiHost
    }
    let passphrase = try? secret.passphrase(for: connection)
    guard let privateKey = try? OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: passphrase)
    else {
      throw AgentError.noPiHost
    }
    let pinnedFingerprint = try? secret.hostKeyFingerprint(for: connection)
    func shellQuoted(_ value: String) -> String {
      "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
    let workspace = record.agentWorkspace ?? ""
    // lint-copy: not-user-facing
    let launch = "exec pi --mode rpc --session \(shellQuoted(agentSessionID))"
    let remoteCommand = workspace.isEmpty ? launch : "cd \(shellQuoted(workspace)) && \(launch)"
    let transport = SSHPiTransport(
      host: connection.host,
      port: connection.port,
      username: connection.username,
      privateKey: privateKey,
      pinnedHostKeySHA256: pinnedFingerprint,
      onHostKeyPinned: { fingerprint in
        // A pin that did not persist refuses the connection: see
        // TOFUHostKeyDelegate.
        (try? secret.setHostKeyFingerprint(fingerprint, for: connection)) != nil
      },
      remoteCommand: remoteCommand
    )
    return PiAdapter(transport: transport)
  }

  func runAgentTurn(
    _ request: ChatRequest,
    in conversationID: ConversationID,
    agentSessionID: String,
    options: SessionRunner.TurnOptions
  ) async throws {
    guard activeTurnModels[conversationID] == nil else {
      throw SessionRunner.RunnerError.busy
    }
    let harness = (try? conversations.conversation(id: conversationID))?.agentHarness ?? .opencode

    if harness == .whelkHub || harness == .acpDsh {
      guard let baseURL = agentBaseURL(for: conversationID) else {
        throw AgentError.noAgentServer
      }
      let adapter = WhelkHubAdapter(
        baseURL: baseURL, sessionID: agentSessionID, token: hubBearer(forHost: baseURL),
        member: agentToken(forHost: baseURL)
      )
      if let text = options.userText {
        try? conversations.appendBatch(
          [
            .messageStart(
              MessageStart(
                messageID: options.userMessageID, role: .user, supersedes: options.userSupersedes
              )),
            .messageDelta(MessageDelta(messageID: options.userMessageID, text: text)),
            .messageEnd(MessageEnd(messageID: options.userMessageID, stopReason: .natural)),
          ]
            + options.mentionSnapshots.map { snapshot in
              var stamped = snapshot
              stamped.messageID = options.userMessageID
              return SessionEvent.contextSnapshot(stamped)
            }, to: conversationID)
      }
      attachToArmedSession(conversationID)
      activeTurnModels[conversationID] = request.model
      defer { activeTurnModels[conversationID] = nil }
      do {
        let withheld = try await adapter.sendMessage(
          request.messages.last?.content ?? "", images: options.images,
          messageID: options.userMessageID.rawValue)
        if withheld { noteImagesWithheld(in: conversationID) }
      } catch {
        try? conversations.append(
          .error(WhelkHubAdapter.sendFailure(underlying: error)),
          to: conversationID
        )
      }
      return
    }

    let session: any AgentSession
    switch harness {
    case .opencode:
      guard let baseURL = agentBaseURL(for: conversationID) else {
        throw AgentError.noAgentServer
      }
      var adapter = OpenCodeAdapter(
        baseURL: baseURL, sessionID: agentSessionID, token: agentToken(forHost: baseURL)
      )
      adapter.onSessionDiff = { [weak self] diffs in
        Task { @MainActor [weak self] in
          self?.sessionDiffs[conversationID] = diffs.isEmpty ? nil : diffs
        }
      }
      session = adapter
    case .pi:
      var adapter = try piAdapter(for: conversationID, agentSessionID: agentSessionID)
      adapter.onFileChange = { [weak self] diff in
        Task { @MainActor [weak self] in
          self?.accumulatePiDiff(diff, for: conversationID)
        }
      }
      activePiAdapters[conversationID] = adapter
      session = adapter
    case .whelkHub, .acpDsh:
      assertionFailure("a server turn must not reach the per-turn runner")
      throw AgentError.noAgentServer
    }
    let runner = runner(for: conversationID)
    activeTurnModels[conversationID] =
      request.model.isEmpty
      ? String(
        localized: "the agent",
        comment:
          "Names who is working when an agent turn has no model id. It fills the placeholder in Waiting for %@."
      )
      : request.model
    #if os(iOS) || os(macOS)
      let phaseDriver = startAgentPhaseDriver(for: conversationID)
    #endif
    defer {
      activeTurnModels[conversationID] = nil
      activePiAdapters[conversationID] = nil
      #if os(iOS) || os(macOS)
        phaseDriver.cancel()
        Task { await SessionAlerts.clearAll(for: conversationID) }
      #endif
      #if os(iOS)
        ArmedSessionLiveActivity.end(conversation: conversationID)
      #endif
      steerTasks[conversationID]?.forEach { $0.cancel() }
      steerTasks[conversationID] = nil
    }
    try await runner.run(request, in: conversationID, using: session, options: options)

    if harness == .pi, let piAdapter = activePiAdapters[conversationID] {
      let dropped = !piAdapter.didSettle
      Task { @MainActor [weak self] in
        await self?.reconcilePi(piAdapter, in: conversationID, dropped: dropped)
      }
    }
  }

  @discardableResult
  private func startAgentPhaseDriver(for conversationID: ConversationID) -> Task<Void, Never> {
    #if os(iOS) || os(macOS)
      let live = holdLiveTranscript(conversationID)
      return Task { @MainActor [weak self, conversations] in
        defer { self?.releaseLiveTranscript(conversationID) }
        let stream = live.updates()
        var wasWaiting = false
        #if os(iOS)
          var wasStreaming = false
        #endif
        do {
          for try await state in stream {
            #if os(iOS)
              if state.isStreaming, !wasStreaming {
                let record = try? conversations.conversation(id: conversationID)
                ArmedSessionLiveActivity.start(
                  conversation: conversationID,
                  name: String(
                    localized: "Work session",
                    comment:
                      "Live Activity title for an armed session; never the conversation's title."
                  ),
                  host: record?.agentHost.flatMap { URL(string: $0)?.host }
                )
              } else if !state.isStreaming, wasStreaming {
                ArmedSessionLiveActivity.end(conversation: conversationID)
              }
              wasStreaming = state.isStreaming
            #endif

            await SessionAlerts.reconcile(
              pending: state.pendingPermission,
              conversation: conversationID,
              name: { nil }
            )

            let waiting = state.pendingPermission != nil
            guard waiting != wasWaiting else { continue }
            wasWaiting = waiting
            #if os(iOS)
              if waiting {
                ArmedSessionLiveActivity.waitingForApproval(conversation: conversationID)
              } else {
                ArmedSessionLiveActivity.resumed(conversation: conversationID)
              }
            #endif
          }
        } catch {
        }
      }
    #else
      return Task {}
    #endif
  }

  private var agentTails: [ConversationID: (generation: UUID, task: Task<Void, Never>)] = [:]

  private(set) var tailWaits: [ConversationID: TailWait] = [:]

  func attachToArmedSessions() {
    guard let records = try? conversations.conversations() else { return }
    for record in records
    where (record.agentHarness == .whelkHub || record.agentHarness == .acpDsh)
      && record.mode == .work
    {
      attachToArmedSession(record.id)
    }
  }

  func armLoop(
    _ conversationID: ConversationID,
    prompt: String,
    maxIterations: UInt32,
    doneMarker: String?,
    maxSpendMicros: UInt64
  ) async -> String? {
    guard let adapter = hubAdapter(for: conversationID) else {
      return String(
        localized:
          "A loop runs on a Whelk Server session. Arm this conversation with a server first.",
        comment: "Shown when /loop is used on a conversation that is not on a server."
      )
    }
    do {
      try await adapter.startLoop(
        prompt: prompt,
        maxIterations: maxIterations,
        doneMarker: doneMarker,
        maxSpendMicros: maxSpendMicros
      )
      return nil
    } catch let error as AdapterError {
      if case .http(let status, let serverMessage) = error, status == 409 {
        return hubSentence(serverMessage)
          ?? String(
            localized: "A loop is already running on this session. Stop it first.",
            comment: "Shown when arming a loop while one is already active."
          )
      }
      return error.userMessage
    } catch {
      return String(
        localized: "The loop did not start: \(error.localizedDescription)",
        comment: "Shown when a loop failed to start for a reason the adapter did not name."
      )
    }
  }

  private func hubSentence(_ body: String?) -> String? {
    AdapterError.serverSentence(in: body)
  }

  func stopLoop(_ conversationID: ConversationID) async -> (String, Bool) {
    guard let adapter = hubAdapter(for: conversationID) else { return (notOnAHubSentence, false) }
    do {
      let stopped = try await adapter.stopLoop()
      return stopped
        ? (
          String(localized: "Loop stopped.", comment: "Shown when /stop ended a running loop."),
          true
        )
        : (
          String(
            localized: "No loop is running on this conversation.",
            comment: "Shown when /stop found nothing to stop."), false
        )
    } catch let error as AdapterError {
      return (error.userMessage, false)
    } catch {
      return (
        String(
          localized: "The loop was not stopped: \(error.localizedDescription)",
          comment: "Shown when stopping a loop failed for a reason the adapter did not name."
        ), false
      )
    }
  }

  func sessionSpend(_ conversationID: ConversationID) async -> String {
    guard let adapter = hubAdapter(for: conversationID) else { return notOnAHubSentence }
    do {
      let status = try await adapter.loopStatus()
      guard
        let row = hubSpendRow(
          spentMicros: status.spentMicros,
          loopActive: status.active,
          spendCapMicros: status.spendCapMicros,
          loopSpentMicros: status.loopSpentMicros
        )
      else {
        return String(
          localized: "This server does not report what a session has spent.",
          comment: "Shown when /spend reaches a server that predates the spend fields."
        )
      }
      let total = row.spent
      guard let cap = row.loopCap, let loopSpent = row.loopUsed else {
        return String(
          localized: "\(total) spent this session.",
          comment: "Shown by /spend when no loop is running.")
      }
      return String(
        localized: "\(total) spent this session. Loop cap \(cap), \(loopSpent) used.",
        comment: "Shown by /spend while a loop is running."
      )
    } catch let error as AdapterError {
      return error.userMessage
    } catch {
      return String(
        localized: "The spend could not be read: \(error.localizedDescription)",
        comment: "Shown when reading spend failed for a reason the adapter did not name."
      )
    }
  }

  struct HubSpend: Identifiable, Sendable, Equatable {
    struct Loop: Sendable, Equatable {
      let cap: String
      let used: String
    }

    let id: ConversationID
    let title: String
    let spent: String
    let loop: Loop?

    static func from(
      id: ConversationID, title: String, status: WhelkHubAdapter.HubLoopStatus
    ) -> HubSpend? {
      guard
        let row = hubSpendRow(
          spentMicros: status.spentMicros,
          loopActive: status.active,
          spendCapMicros: status.spendCapMicros,
          loopSpentMicros: status.loopSpentMicros
        )
      else { return nil }
      let loop: Loop? = {
        guard let cap = row.loopCap, let used = row.loopUsed else { return nil }
        return Loop(cap: cap, used: used)
      }()
      return HubSpend(id: id, title: title, spent: row.spent, loop: loop)
    }
  }

  func hubSpend() async -> [HubSpend] {
    let armed = ((try? conversations.conversations()) ?? []).filter {
      $0.agentHarness == .whelkHub && $0.mode == .work
    }
    let asked: [(ConversationRecord, WhelkHubAdapter)] = armed.compactMap { record in
      hubAdapter(for: record.id).map { (record, $0) }
    }
    return await withTaskGroup(of: HubSpend?.self) { group in
      for (record, adapter) in asked {
        group.addTask {
          guard let status = try? await adapter.loopStatus() else { return nil }
          return HubSpend.from(id: record.id, title: record.title, status: status)
        }
      }
      var rows: [HubSpend] = []
      for await row in group {
        if let row { rows.append(row) }
      }
      return rows.sorted {
        switch $0.title.caseInsensitiveCompare($1.title) {
        case .orderedAscending: return true
        case .orderedDescending: return false
        case .orderedSame: return $0.id.rawValue < $1.id.rawValue
        }
      }
    }
  }

  func mentionCandidates(
    for conversationID: ConversationID,
    prefix: String
  ) async -> WhelkHubAdapter.MentionCandidates? {
    let grants = mentionGrants
    let held = await Task.detached { (try? grants.grants()) ?? [] }.value
    let names = held.map(\.name)
    if let named = mentionGrantNamed(mention: prefix, grantNames: names),
      let grant = held.first(where: { $0.name == named })
    {
      let under = mentionUnderGrant(mention: prefix, grantName: named)
      let environment = self
      guard
        let offered = await Task.detached(priority: .userInitiated) { () -> MentionListing? in
          guard let root = await environment.folderURL(for: grant) else { return nil }
          let opened = root.startAccessingSecurityScopedResource()
          defer { if opened { root.stopAccessingSecurityScopedResource() } }
          return mentionLocalCandidates(root: root.path, prefix: under)
        }.value
      else { return nil }
      return WhelkHubAdapter.MentionCandidates(
        candidates: offered.names.map { "\(grant.name)/\($0)" },
        total: Int64(offered.total)
      )
    }
    if let adapter = hubAdapter(for: conversationID) {
      return try? await adapter.mentionCandidates(prefix: prefix)
    }
    guard !held.isEmpty else { return nil }
    let matching =
      names
      .filter { mentionNameMatches(name: $0, needle: prefix) }
      .map { "\($0)/" }
    return WhelkHubAdapter.MentionCandidates(candidates: matching, total: Int64(matching.count))
  }

  func folderURL(for grant: MentionGrantRecord) -> URL? {
    guard let data = Data(base64Encoded: grant.token) else { return nil }
    var stale = false
    return try? URL(
      resolvingBookmarkData: data,
      options: bookmarkResolutionOptions,
      relativeTo: nil,
      bookmarkDataIsStale: &stale
    )
  }

  private var bookmarkResolutionOptions: URL.BookmarkResolutionOptions {
    #if os(macOS)
      return [.withSecurityScope]
    #else
      return []
    #endif
  }

  func hubEndpoint() -> (host: URL, token: String?)? {
    guard let row = (try? servers.agentServers())?.first(where: { $0.kind == .whelkHub }) else {
      return nil
    }
    let token = (try? servers.apiKey(for: row.id)).flatMap { $0.isEmpty ? nil : $0 }
    return (row.baseURL, token)
  }

  func listHubSessions() async throws -> [HubSessionSummary] {
    guard let endpoint = hubEndpoint() else { throw AgentError.noAgentServer }
    return try await WhelkHubAdapter.listSessions(
      baseURL: endpoint.host, token: hubBearer(forHost: endpoint.host),
      member: agentToken(forHost: endpoint.host))
  }

  func listHubSessionGroups() async throws -> [HubSessionGroup] {
    guard let endpoint = hubEndpoint() else { throw AgentError.noAgentServer }
    return try await WhelkHubAdapter.listSessionGroups(
      baseURL: endpoint.host, token: hubBearer(forHost: endpoint.host),
      member: agentToken(forHost: endpoint.host))
  }

  private func ownerAdapter(for summary: HubSessionSummary) throws -> (WhelkHubAdapter, URL) {
    guard let endpoint = hubEndpoint() else { throw AgentError.noAgentServer }
    let adapter = WhelkHubAdapter(
      baseURL: endpoint.host, sessionID: summary.sessionId,
      token: hubBearer(forHost: endpoint.host), member: agentToken(forHost: endpoint.host))
    return (adapter, endpoint.host)
  }

  func shareHubSession(_ summary: HubSessionSummary) async throws -> String {
    let (adapter, host) = try ownerAdapter(for: summary)
    let share = try await adapter.share(sessionID: summary.sessionId)
    let name = summary.workspace.split(separator: "/").last.map(String.init)
    return encodeWatchLink(
      link: WatchLink(
        url: host.absoluteString, share: share, title: name?.isEmpty == false ? name : nil))
  }

  func unshareHubSession(_ summary: HubSessionSummary) async throws {
    let (adapter, _) = try ownerAdapter(for: summary)
    try await adapter.unshare(sessionID: summary.sessionId)
  }

  func watchCandidates(for link: WatchLink) -> [(baseURL: URL, bearer: String?)] {
    let hubs = ((try? servers.agentServers()) ?? []).filter { $0.kind == .whelkHub }
    let ordered = watchServers(
      linkUrl: link.url, servers: hubs.map(\.baseURL.absoluteString))
    return ordered.compactMap { raw in
      guard let url = URL(string: raw) else { return nil }
      return (url, hubBearer(forHost: url))
    }
  }

  func whileAway(since: Int64?) async throws -> HubAway {
    guard let endpoint = hubEndpoint() else { throw AgentError.noAgentServer }
    return try await WhelkHubAdapter.whileAway(
      since: since, baseURL: endpoint.host, token: hubBearer(forHost: endpoint.host),
      member: agentToken(forHost: endpoint.host))
  }

  @discardableResult
  func attachToAwaySession(id: String, title: String) throws -> ConversationID {
    try attachToHubSession(sessionID: id, workspace: "", model: "", title: title)
  }

  @discardableResult
  func attachToHubSession(_ summary: HubSessionSummary) throws -> ConversationID {
    try attachToHubSession(
      sessionID: summary.sessionId,
      workspace: summary.workspace,
      model: summary.model,
      title: hubSessionTitle(summary))
  }

  func attachToChildSession(
    _ child: TranscriptMessage.ChildSessionView, of parent: ConversationID
  ) throws -> ConversationID {
    let record = (try? conversations.conversation(id: parent)) ?? nil
    return try attachToHubSession(
      sessionID: child.sessionID,
      workspace: record?.agentWorkspace ?? "",
      model: record?.modelId ?? "",
      title: childSessionTitle(child))
  }

  private func childSessionTitle(_ child: TranscriptMessage.ChildSessionView) -> String {
    let line = child.prompt.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
    let trimmed = line.trimmingCharacters(in: .whitespaces)
    return trimmed.isEmpty ? child.sessionID : String(trimmed.prefix(80))
  }

  private func attachToHubSession(
    sessionID: String, workspace rawWorkspace: String, model: String, title: String
  ) throws -> ConversationID {
    guard let endpoint = hubEndpoint() else { throw AgentError.noAgentServer }
    let host = endpoint.host

    if let existing = (try? conversations.conversations())?.first(where: { record in
      record.agentHarness == .whelkHub
        && record.agentSessionId == sessionID
        && (record.agentHost.flatMap { URL(userEntered: $0) }?.namesSameEndpoint(as: host) ?? false)
    }) {
      attachToArmedSession(existing.id)
      return existing.id
    }

    let workspace = rawWorkspace.isEmpty ? nil : rawWorkspace
    let record = try conversations.createConversation(
      title: title,
      modelID: model.isEmpty ? nil : model
    )
    try conversations.appendBatch(
      [
        .agentBoundary(
          AgentBoundary(
            armed: true,
            harness: AgentHarness.whelkHub.rawValue,
            host: host.absoluteString,
            workspace: workspace,
            sessionId: sessionID,
            seededFromTranscript: false
          ))
      ],
      to: record.id,
      binding: AgentBindingChange(
        harness: .whelkHub, host: host.absoluteString, workspace: workspace, sessionID: sessionID)
    )
    attachToArmedSession(record.id)
    return record.id
  }

  private func hubSessionTitle(_ summary: HubSessionSummary) -> String {
    let workspace = summary.workspace.trimmingCharacters(in: .whitespacesAndNewlines)
    let name = workspace.split(separator: "/").last.map(String.init) ?? ""
    return name.isEmpty ? summary.sessionId : name
  }

  func judge(
    conversation: ConversationID, message: MessageID, kind: VerdictKind, correction: String?
  ) async throws {
    if let adapter = hubAdapter(for: conversation) {
      try await adapter.verdict(messageID: message, kind: kind, correction: correction)
      return
    }
    _ = try conversations.appendBatch(
      [.verdict(Verdict(messageID: message, verdict: kind, correction: correction))],
      to: conversation)
  }

  func hubAdapter(for conversationID: ConversationID) -> WhelkHubAdapter? {
    guard let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.agentHarness == .whelkHub,
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { return nil }
    return WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
  }

  private var notOnAHubSentence: String {
    String(
      localized: "This conversation is not connected to a Whelk Server.",
      comment: "Shown when a command that needs a server session is used without one."
    )
  }

  func attachToArmedSession(_ conversationID: ConversationID) {
    guard agentTails[conversationID] == nil,
      let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.agentHarness == .whelkHub || record.agentHarness == .acpDsh,
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { return }

    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    let since = record.agentCursor ?? WhelkHubAdapter.replayFromStart
    let store = conversations
    let generation = UUID()

    let phaseDriver = startAgentPhaseDriver(for: conversationID)

    agentTails[conversationID] = (
      generation,
      Task.detached(priority: .utility) { [weak self] in
        defer {
          phaseDriver.cancel()
          Task { @MainActor [weak self] in
            let slot = self?.agentTails[conversationID]
            if let slot, slot.generation != generation { return }
            self?.agentTails[conversationID] = nil
            self?.tailWaits[conversationID] = nil
            #if os(iOS)
              ArmedSessionLiveActivity.end(conversation: conversationID)
            #endif
            #if os(iOS) || os(macOS)
              await SessionAlerts.clearAll(for: conversationID)
            #endif
          }
        }
        let follower = ArmedSessionFollower(
          events: { cursor in adapter.events(sessionID: sessionID, since: cursor) },
          write: { events, cursor in
            let batch = AppEnvironment.withFollowUps(events) {
              try store.queueEvents(for: conversationID)
            }
            _ = try store.appendFromAgent(batch, to: conversationID, cursor: cursor)
          },
          record: { event in
            _ = try? store.appendFromAgent([event], to: conversationID, cursor: nil)
          },
          waiting: { [weak self] wait in
            await self?.showTailWait(wait, in: conversationID, generation: generation)
          }
        )
        await follower.follow(since: since)
      }
    )
    Task { await drainArmedFollowUps(in: conversationID) }
  }

  private func showTailWait(_ wait: TailWait?, in conversationID: ConversationID, generation: UUID)
  {
    guard agentTails[conversationID]?.generation == generation else { return }
    tailWaits[conversationID] = wait
  }

  func abortAgentTurn(in conversationID: ConversationID) async {
    guard let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.agentHarness == .whelkHub || record.agentHarness == .acpDsh,
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { return }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    try? await adapter.abort()
  }

  func listCheckpoints(in conversationID: ConversationID) async -> [WhelkHubAdapter.Checkpoint] {
    guard let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.agentHarness == .whelkHub || record.agentHarness == .acpDsh,
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { return [] }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    return (try? await adapter.checkpoints()) ?? []
  }

  func rewind(in conversationID: ConversationID, to index: Int) async -> String? {
    guard let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.agentHarness == .whelkHub || record.agentHarness == .acpDsh,
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { return notOnAHubSentence }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    do {
      try await adapter.rewind(to: index)
      return nil
    } catch let error as AdapterError {
      return error.userMessage
    } catch {
      return String(
        localized: "Couldn't rewind the workspace. Try again.",
        comment: "Shown when a workspace rewind request fails for an unknown reason."
      )
    }
  }

  func detachFromArmedSession(_ conversationID: ConversationID) {
    armTasks[conversationID]?.cancel()
    armTasks[conversationID] = nil
    agentTails[conversationID]?.task.cancel()
    agentTails[conversationID] = nil
    tailWaits[conversationID] = nil
    steerTasks[conversationID]?.forEach { $0.cancel() }
    steerTasks[conversationID] = nil
  }

  private func reconcilePi(
    _ adapter: PiAdapter,
    in conversationID: ConversationID,
    dropped: Bool
  ) async {
    let cursor = (try? conversations.conversation(id: conversationID))?.piCursor
    let supersedes = dropped ? await droppedTurnAssistantMessageIDs(in: conversationID) : []
    do {
      let result = try await adapter.reconcile(since: cursor, superseding: supersedes)
      let stillTrailing = await droppedTurnAssistantMessageIDs(in: conversationID) == supersedes
      let backfill = (dropped && stillTrailing) ? result.events : []
      try conversations.appendBatch(backfill, to: conversationID, piCursor: result.leafId)
    } catch {
    }
  }

  private func droppedTurnAssistantMessageIDs(in conversationID: ConversationID) async
    -> [MessageID]
  {
    guard let state = try? await currentTranscript(for: conversationID) else { return [] }
    var ids: [MessageID] = []
    for message in state.messages.reversed() {
      if message.role == .user { break }
      if message.role == .assistant { ids.append(message.id) }
    }
    return ids.reversed()
  }

  func steerAgent(_ text: String, in conversationID: ConversationID, agentSessionID: String) throws
  {
    let harness = (try? conversations.conversation(id: conversationID))?.agentHarness ?? .opencode
    guard harness == .opencode || harness == .pi, activeTurnModels[conversationID] != nil else {
      throw AgentError.turnNotRunning
    }

    let messageID = MessageID.generate()
    try conversations.appendBatch(
      [
        .messageStart(MessageStart(messageID: messageID, role: .user)),
        .messageDelta(MessageDelta(messageID: messageID, text: text)),
        .messageEnd(MessageEnd(messageID: messageID, stopReason: .natural)),
      ], to: conversationID)

    switch harness {
    case .opencode:
      guard let baseURL = agentBaseURL(for: conversationID) else {
        throw AgentError.noAgentServer
      }
      let adapter = OpenCodeAdapter(
        baseURL: baseURL, sessionID: agentSessionID, token: agentToken(forHost: baseURL))
      let (failures, task) = adapter.steer(text, model: agentModel(forHost: baseURL))
      if let task {
        steerTasks[conversationID, default: []].append(task)
      }
      Task { @MainActor [weak self] in
        try? await Task.sleep(for: .seconds(5))
        guard let failure = failures.value else { return }
        if failure is CancellationError { return }
        if let urlError = failure as? URLError, urlError.code == .cancelled { return }
        self?.agentNotices[conversationID] = String(
          localized:
            "Your last message may not have reached the agent. Check the server and send it again.",
          comment: "Shown when a steer message to a server agent failed to send.")
      }
    case .pi:
      guard let adapter = activePiAdapters[conversationID] else {
        throw AgentError.turnNotRunning
      }
      let task = Task { @MainActor [weak self] in
        do {
          try await adapter.steer(text)
        } catch {
          self?.agentNotices[conversationID] = String(
            localized:
              "Your last message may not have reached the agent. The SSH connection may have dropped.",
            comment: "Shown when a steer message to a pi agent over SSH failed to send.")
        }
      }
      steerTasks[conversationID, default: []].append(task)
    case .whelkHub, .acpDsh:
      break
    }
  }

  func fetchAgentDiff(for conversationID: ConversationID) async throws -> [FileDiff] {
    guard let record = try? conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId
    else {
      return []
    }
    switch record.agentHarness ?? .opencode {
    case .opencode:
      guard let baseURL = agentBaseURL(for: conversationID) else { return [] }
      let adapter = OpenCodeAdapter(
        baseURL: baseURL, sessionID: sessionID, token: agentToken(forHost: baseURL))
      let diffs = try await adapter.fetchDiff()
      sessionDiffs[conversationID] = diffs.isEmpty ? nil : diffs
      return diffs
    case .pi:
      return Array((piDiffsByFile[conversationID] ?? [:]).values)
    case .whelkHub, .acpDsh:
      guard let baseURL = agentBaseURL(for: conversationID) else { return [] }
      let adapter = WhelkHubAdapter(
        baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
        member: agentToken(forHost: baseURL))
      let diffs = UnifiedDiffParser.parse(try await adapter.fetchDiff())
      sessionDiffs[conversationID] = diffs.isEmpty ? nil : diffs
      return diffs
    }
  }

  func connectorAuthURL(
    for conversationID: ConversationID, connector: String
  ) async throws -> URL? {
    guard let record = try? conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId,
      (record.agentHarness ?? .opencode) == .whelkHub,
      let baseURL = agentBaseURL(for: conversationID)
    else {
      return nil
    }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    return try await adapter.connectorAuthURL(connector)
  }

  func setConnectorAccess(
    for conversationID: ConversationID, connector: String, access: String
  ) async throws -> Bool {
    let armed = (try? conversations.conversation(id: conversationID))?.mode == .work
    guard
      let baseURL = armed
        ? agentBaseURL(for: conversationID) : catalogServer(for: conversationID)
    else {
      return false
    }
    try await WhelkHubAdapter.setConnectorAccess(
      baseURL: baseURL, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL), connector: connector, access: access)
    return true
  }

  func fetchAgentConnectors(
    for conversationID: ConversationID
  ) async throws -> [WhelkHubAdapter.ConnectorInfo] {
    guard let record = try? conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId,
      (record.agentHarness ?? .opencode) == .whelkHub,
      let baseURL = agentBaseURL(for: conversationID)
    else {
      return []
    }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    return try await adapter.connectors().filter { allowsConnector($0.id) }
  }

  func fetchServerCatalog(
    for conversationID: ConversationID
  ) async throws -> [WhelkHubAdapter.ConnectorInfo] {
    guard let baseURL = catalogServer(for: conversationID) else { return [] }
    let catalog = try await WhelkHubAdapter.catalog(
      baseURL: baseURL, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL))
    return catalog.filter { allowsConnector($0.id) }
  }

  func pluginCatalog() async throws -> [WhelkHubAdapter.PluginCatalogEntry] {
    guard let server = whelkServer() else { return [] }
    let adapter = WhelkHubAdapter(baseURL: server.url, sessionID: "", token: server.token)
    return try await adapter.pluginCatalog()
  }

  func installPlugin(_ id: String) async throws -> [WhelkHubAdapter.PluginCatalogEntry] {
    guard let server = whelkServer() else { return [] }
    let adapter = WhelkHubAdapter(baseURL: server.url, sessionID: "", token: server.token)
    return try await adapter.installPlugin(id)
  }

  func uninstallPlugin(_ id: String) async throws -> [WhelkHubAdapter.PluginCatalogEntry] {
    guard let server = whelkServer() else { return [] }
    let adapter = WhelkHubAdapter(baseURL: server.url, sessionID: "", token: server.token)
    return try await adapter.uninstallPlugin(id)
  }

  func fetchAgentMcpServers(
    for conversationID: ConversationID
  ) async throws -> [WhelkHubAdapter.NamedMcpServer] {
    guard let baseURL = catalogServer(for: conversationID) else { return [] }
    return try await WhelkHubAdapter.mcpServers(
      baseURL: baseURL, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL))
  }

  func fetchDevices(for conversationID: ConversationID) async throws -> [DeviceSummary]? {
    guard let baseURL = catalogServer(for: conversationID) else { return nil }
    return try await DeviceListClient.list(baseURL: baseURL, token: hubBearer(forHost: baseURL))
  }

  func fetchSkills(for conversationID: ConversationID) async throws -> [SkillSummary]? {
    guard let baseURL = catalogServer(for: conversationID) else { return nil }
    return try await SkillListClient.list(baseURL: baseURL, token: hubBearer(forHost: baseURL))
  }

  private func catalogServer(for conversationID: ConversationID) -> URL? {
    if let serverID = (try? conversations.conversation(id: conversationID))?.serverId,
      let row = (try? servers.servers())?
        .first(where: { $0.id == serverID && $0.kind == .whelkHub })
    {
      return row.baseURL
    }
    return whelkServer()?.url
  }

  func fetchBroughtConnectors(
    for conversationID: ConversationID
  ) async throws -> WhelkHubAdapter.BroughtConnectors {
    guard let record = try? conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId,
      (record.agentHarness ?? .opencode) == .whelkHub,
      let baseURL = agentBaseURL(for: conversationID)
    else {
      return WhelkHubAdapter.BroughtConnectors(gatewayEnabled: false, brought: [])
    }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    return try await adapter.broughtConnectors()
  }

  func setAgentConnector(
    for conversationID: ConversationID, id: String, enabled: Bool
  ) async throws {
    guard !enabled || allowsConnector(id),
      let record = try? conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId,
      (record.agentHarness ?? .opencode) == .whelkHub,
      let baseURL = agentBaseURL(for: conversationID)
    else {
      return
    }
    let adapter = WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL)
    )
    try await adapter.setConnector(id, enabled: enabled)
  }

  enum PermissionAnswerFailure {
    case noSession
    case refused(AdapterError)

    var userMessage: String {
      switch self {
      case .noSession:
        return String(
          localized:
            "That answer couldn't be delivered. The session's connection is gone, so open the conversation to reconnect it.",
          comment:
            "Shown when a parked approval can't be sent because the agent session is unreachable."
        )
      case .refused(let error):
        return error.userMessage
      }
    }

    var likelyApplied: Bool {
      switch self {
      case .noSession:
        return false
      case .refused(let error):
        switch error {
        case .network, .connectivityTimeout, .serverAnswerUnreadable:
          return true
        default:
          return false
        }
      }
    }
  }

  func respondToPermission(
    conversationID: ConversationID,
    request: PermissionRequestID,
    option: PermissionOptionID
  ) async -> PermissionAnswerFailure? {
    #if DEBUG
      if ProcessInfo.processInfo.arguments.contains("-whelk-slow-answer") {
        try? await Task.sleep(for: .seconds(2))
      }
    #endif
    guard let record = try? conversations.conversation(id: conversationID),
      let sessionID = record.agentSessionId
    else {
      return .noSession
    }
    let session: any AgentSession
    switch record.agentHarness ?? .opencode {
    case .opencode:
      guard let baseURL = agentBaseURL(for: conversationID) else { return .noSession }
      session = OpenCodeAdapter(
        baseURL: baseURL, sessionID: sessionID, token: agentToken(forHost: baseURL))
    case .pi:
      guard let adapter = activePiAdapters[conversationID] else { return .noSession }
      session = adapter
    case .whelkHub, .acpDsh:
      guard let baseURL = agentBaseURL(for: conversationID) else { return .noSession }
      session = WhelkHubAdapter(
        baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
        member: agentToken(forHost: baseURL))
    }
    do {
      try await session.respond(to: request, selecting: option)
      return nil
    } catch let error as AdapterError {
      return .refused(error)
    } catch let urlError as URLError {
      return .refused(.network(urlError.code, description: urlError.localizedDescription))
    } catch {
      return .noSession
    }
  }
}

extension RoutingRefusal {
  var errorReason: ErrorReason {
    switch self {
    case .noServer: .noServer
    case .onDeviceUnsupported: .onDeviceUnavailable
    case .onDeviceNotDownloaded: .onDeviceNotDownloaded
    case .onDeviceTooLong: .onDeviceTooLong
    }
  }
}

extension ServerConfig {
  /// The row when the predicate holds, else nothing: the shape a site that
  /// wants "the server, if it is an agent server" reads in one line.
  fileprivate func takeIf(_ keep: (ServerConfig) -> Bool) -> ServerConfig? {
    keep(self) ? self : nil
  }
}
