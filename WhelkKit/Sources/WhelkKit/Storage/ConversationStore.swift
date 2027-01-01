import Foundation
import WhelkCore

public struct ConversationRecord: Codable, Sendable, Equatable, Identifiable {
  public var id: ConversationID
  public var title: String
  public var createdAt: Date
  public var updatedAt: Date
  public var pinned: Bool
  public var serverId: ServerID?
  public var modelId: String?
  public var systemPrompt: String?
  public var reasoningEffort: String?
  public var agentSessionId: String?
  public var agentHarness: AgentHarness?
  public var agentHost: String?
  public var agentWorkspace: String?
  public var projectId: ProjectID?
  public var piCursor: String?
  public var presetConnectorIds: String
  public var presetConnectorIDs: [String] {
    get {
      (try? JSONDecoder().decode([String].self, from: Data(presetConnectorIds.utf8))) ?? []
    }
    set {
      presetConnectorIds =
        (try? String(decoding: JSONEncoder().encode(newValue), as: UTF8.self)) ?? "[]"
    }
  }
  public var agentCursor: Int?
  public var draft: String?

  public var mode: SessionMode {
    sessionModeOf(armed: agentSessionId != nil)
  }

  public init(
    id: ConversationID = .generate(),
    title: String,
    createdAt: Date = Date(),
    updatedAt: Date = Date(),
    pinned: Bool = false,
    serverId: ServerID? = nil,
    modelId: String? = nil,
    systemPrompt: String? = nil,
    reasoningEffort: String? = nil,
    agentSessionId: String? = nil,
    agentHarness: AgentHarness? = nil,
    agentHost: String? = nil,
    agentWorkspace: String? = nil,
    projectId: ProjectID? = nil,
    piCursor: String? = nil,
    agentCursor: Int? = nil,
    presetConnectorIDs: [String] = []
  ) {
    self.presetConnectorIds =
      (try? String(decoding: JSONEncoder().encode(presetConnectorIDs), as: UTF8.self)) ?? "[]"
    self.id = id
    self.title = title
    self.createdAt = createdAt
    self.updatedAt = updatedAt
    self.pinned = pinned
    self.serverId = serverId
    self.modelId = modelId
    self.systemPrompt = systemPrompt
    self.reasoningEffort = reasoningEffort
    self.agentSessionId = agentSessionId
    self.agentHarness = agentHarness
    self.agentHost = agentHost
    self.agentWorkspace = agentWorkspace
    self.projectId = projectId
    self.piCursor = piCursor
    self.agentCursor = agentCursor
  }
}

extension ConversationRecord {
  var listed: ConversationRecord {
    var listed = self
    listed.agentCursor = nil
    listed.piCursor = nil
    listed.draft = nil
    return listed
  }

  init(_ row: ConversationRow) {
    self.init(
      id: ConversationID(row.id),
      title: row.title,
      createdAt: Date(recordMillis: row.createdAt),
      updatedAt: Date(recordMillis: row.updatedAt),
      pinned: row.pinned,
      serverId: row.serverId.map { ServerID($0) },
      modelId: row.modelId,
      systemPrompt: row.systemPrompt,
      reasoningEffort: row.reasoningEffort,
      agentSessionId: row.agentSessionId,
      agentHarness: row.agentHarness.flatMap(AgentHarness.init(rawValue:)),
      agentHost: row.agentHost,
      agentWorkspace: row.agentWorkspace,
      projectId: row.projectId.map { ProjectID($0) },
      piCursor: row.piCursor,
      agentCursor: row.agentCursor.map { Int($0) }
    )
    presetConnectorIds = row.presetConnectorIds
    draft = row.draft
  }

  var row: ConversationRow {
    ConversationRow(
      id: id.rawValue,
      title: title,
      createdAt: createdAt.recordMillis,
      updatedAt: updatedAt.recordMillis,
      pinned: pinned,
      serverId: serverId?.rawValue,
      modelId: modelId,
      systemPrompt: systemPrompt,
      projectId: projectId?.rawValue,
      agentSessionId: agentSessionId,
      agentHarness: agentHarness?.rawValue,
      agentHost: agentHost,
      agentWorkspace: agentWorkspace,
      agentCursor: agentCursor.map { Int64($0) },
      draft: draft,
      presetConnectorIds: presetConnectorIds,
      piCursor: piCursor,
      reasoningEffort: reasoningEffort
    )
  }
}

public struct EventRecord: Sendable, Equatable {
  public static let currentSchemaVersion = 1

  public var conversationID: ConversationID
  public var seq: Int64
  public var timestamp: Date
  public var schemaVersion: Int
  public var event: SessionEvent
  public var chain: String
  public var device: String
  public var payloadJSON: String

  public init(
    conversationID: ConversationID,
    seq: Int64,
    timestamp: Date,
    schemaVersion: Int = EventRecord.currentSchemaVersion,
    event: SessionEvent,
    chain: String = "",
    device: String = "",
    payloadJSON: String = ""
  ) {
    self.conversationID = conversationID
    self.seq = seq
    self.timestamp = timestamp
    self.schemaVersion = schemaVersion
    self.event = event
    self.chain = chain
    self.device = device
    self.payloadJSON = payloadJSON
  }

  init(_ row: StoredRow) throws {
    self.init(
      conversationID: ConversationID(row.conversationId),
      seq: row.seq,
      timestamp: Date(recordMillis: row.timestamp),
      schemaVersion: Int(row.schemaVersion),
      event: try JSONDecoder().decode(SessionEvent.self, from: Data(row.payload.utf8)),
      chain: row.chain,
      device: row.device,
      payloadJSON: row.payload
    )
  }

  func encodedPayload() throws -> String {
    if !payloadJSON.isEmpty { return payloadJSON }
    return String(decoding: try JSONEncoder().encode(event), as: UTF8.self)
  }

  public func foldRow() throws -> FoldRow {
    FoldRow(
      cursor: EventCursor(self),
      timestampMillis: timestamp.recordMillis,
      payload: try encodedPayload())
  }
}

public struct FoldRow: Sendable, Equatable {
  public let cursor: EventCursor
  public let timestampMillis: Int64
  public let payload: String

  public init(cursor: EventCursor, timestampMillis: Int64, payload: String) {
    self.cursor = cursor
    self.timestampMillis = timestampMillis
    self.payload = payload
  }

  init(_ row: StoredRow) {
    self.init(
      cursor: EventCursor(seq: row.seq, device: row.device),
      timestampMillis: row.timestamp,
      payload: row.payload)
  }
}

extension EventCursor {
  init(_ record: EventRecord) {
    self.init(seq: record.seq, device: record.device)
  }
}

extension NewEvent {
  init(_ event: SessionEvent) throws {
    self.init(
      typeTag: event.typeTag,
      payload: String(decoding: try JSONEncoder().encode(event), as: UTF8.self))
  }
}

public struct AgentBindingChange: Sendable, Equatable {
  public var harness: AgentHarness?
  public var host: String?
  public var workspace: String?
  public var sessionID: String?

  public init(
    harness: AgentHarness? = nil, host: String? = nil, workspace: String? = nil,
    sessionID: String? = nil
  ) {
    self.harness = harness
    self.host = host
    self.workspace = workspace
    self.sessionID = sessionID
  }

  public static let disarmed = AgentBindingChange()

  var binding: AgentBinding {
    AgentBinding(
      sessionId: sessionID, harness: harness?.rawValue, host: host, workspace: workspace)
  }
}

public final class ConversationStore: Sendable {
  private let record: WhelkRecord
  private let projector: Projector

  public init(record: WhelkRecord, projector: Projector) {
    self.record = record
    self.projector = projector
  }

  convenience init(record: WhelkRecord) {
    self.init(record: record, projector: SwiftProjector())
  }

  private var store: Record { record.store }

  public static let defaultTitle = String(
    localized: "New Conversation",
    bundle: .module,
    comment: "Default title for a conversation before it is renamed or auto-titled."
  )

  public static func isUntitled(_ title: String) -> Bool {
    let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty || trimmed == defaultTitle
  }

  @discardableResult
  public func createConversation(
    title: String? = nil,
    serverID: ServerID? = nil,
    modelID: String? = nil,
    systemPrompt: String? = nil,
    agentSessionID: String? = nil,
    projectID: ProjectID? = nil,
    pinned: Bool = false,
    createdAt: Date = Date(),
    updatedAt: Date? = nil,
    presetConnectorIDs: [String] = []
  ) throws -> ConversationRecord {
    let resolvedTitle = title ?? Self.defaultTitle
    let row = ConversationRecord(
      title: resolvedTitle, createdAt: createdAt, updatedAt: updatedAt ?? createdAt,
      pinned: pinned, serverId: serverID,
      modelId: modelID, systemPrompt: systemPrompt,
      agentSessionId: agentSessionID, projectId: projectID,
      presetConnectorIDs: presetConnectorIDs
    ).row
    try store.createConversation(row: row)
    return ConversationRecord(row)
  }

  public func conversations() throws -> [ConversationRecord] {
    try store.conversations().map(ConversationRecord.init)
  }

  public func conversation(id: ConversationID) throws -> ConversationRecord? {
    try store.conversation(id: id.rawValue).map(ConversationRecord.init)
  }

  public func updateConversation(_ conversation: ConversationRecord) throws {
    _ = try store.updateConversation(row: conversation.row)
  }

  @discardableResult
  public func forkConversation(
    _ parentID: ConversationID,
    afterMessage messageID: MessageID,
    title: String? = nil
  ) throws -> ConversationRecord? {
    let outcome = try store.forkConversation(
      parentId: parentID.rawValue, afterMessage: messageID.rawValue, title: title)
    switch outcome.refusal {
    case .turnUnfinished: throw ForkRefused()
    case .unreadableLog: throw LogDecodeError(detail: "whelk-record refused the event log")
    case nil: return outcome.conversation.map(ConversationRecord.init)
    }
  }

  public func startSealedCopy(from conversationID: ConversationID) throws -> ConversationRecord? {
    let outcome = try store.startSealedCopy(conversationId: conversationID.rawValue, title: nil)
    switch outcome.refusal {
    case .turnUnfinished: return nil
    case .unreadableLog: throw LogDecodeError(detail: "whelk-record refused the event log")
    case nil: return outcome.conversation.map(ConversationRecord.init)
    }
  }

  public func deleteConversation(id: ConversationID) throws {
    try store.deleteConversation(id: id.rawValue)
  }

  @discardableResult
  public func pruneConversations(updatedBeforeMs cutoffMs: Int64) throws -> [ConversationID] {
    try store.pruneConversationsBefore(cutoffMs: cutoffMs).map { ConversationID(rawValue: $0) }
  }

  public func setPinned(_ pinned: Bool, id: ConversationID) throws {
    try store.setPinned(id: id.rawValue, pinned: pinned)
  }

  public func setTitle(_ title: String, id: ConversationID) throws {
    try store.setTitle(id: id.rawValue, title: title)
  }

  public func setModelID(_ modelID: String?, id: ConversationID) throws {
    try store.setModelId(id: id.rawValue, modelId: modelID)
  }

  @discardableResult
  public func append(_ event: SessionEvent, to conversationID: ConversationID) throws -> EventRecord
  {
    try appendBatch([event], to: conversationID).first!
  }

  @discardableResult
  public func appendBatch(_ events: [SessionEvent], to conversationID: ConversationID) throws
    -> [EventRecord]
  {
    guard !events.isEmpty else { return [] }
    return try store.append(
      conversationId: conversationID.rawValue, events: events.map(NewEvent.init)
    )
    .map(EventRecord.init)
  }

  @discardableResult
  public func appendFromAgent(
    _ events: [SessionEvent],
    to conversationID: ConversationID,
    cursor: Int?
  ) throws -> [EventRecord] {
    try store.appendFromAgent(
      conversationId: conversationID.rawValue, events: events.map(NewEvent.init),
      cursor: cursor.map { Int64($0) }
    ).map(EventRecord.init)
  }

  @discardableResult
  public func appendBatch(
    _ events: [SessionEvent],
    to conversationID: ConversationID,
    binding: AgentBindingChange
  ) throws -> [EventRecord] {
    try append(
      events, to: conversationID,
      updating: ConversationUpdate(binding: binding.binding, piCursor: nil))
  }

  @discardableResult
  public func appendBatch(
    _ events: [SessionEvent],
    to conversationID: ConversationID,
    piCursor: String?
  ) throws -> [EventRecord] {
    try append(
      events, to: conversationID, updating: ConversationUpdate(binding: nil, piCursor: piCursor))
  }

  private func append(
    _ events: [SessionEvent], to conversationID: ConversationID, updating update: ConversationUpdate
  ) throws -> [EventRecord] {
    try store.appendUpdating(
      conversationId: conversationID.rawValue, events: events.map(NewEvent.init), update: update
    ).map(EventRecord.init)
  }

  public func importEvents(
    _ events: [(timestamp: Date, event: SessionEvent)],
    to conversationID: ConversationID
  ) throws {
    guard !events.isEmpty else { return }
    _ = try store.importEvents(
      conversationId: conversationID.rawValue,
      events: events.map { row in
        let event = try NewEvent(row.event)
        return TimedNewEvent(
          timestamp: row.timestamp.recordMillis, typeTag: event.typeTag, payload: event.payload)
      })
  }

  @discardableResult
  public func applyRemoteEvent(
    conversationID: ConversationID,
    device: String,
    seq: Int64,
    timestampMillis: Int64,
    typeTag: String,
    payload: String,
    chain: String
  ) throws -> Bool {
    try applyRemoteEvents([
      RemoteEvent(
        conversationID: conversationID, device: device, seq: seq,
        timestampMillis: timestampMillis, typeTag: typeTag, payload: payload, chain: chain)
    ]) > 0
  }

  @discardableResult
  public func applyRemoteEvents(_ events: [RemoteEvent]) throws -> Int {
    guard !events.isEmpty else { return 0 }
    return Int(
      try store.applyRemoteEvents(
        events: events.map {
          RemoteEventRow(
            conversationId: $0.conversationID.rawValue, device: $0.device, seq: $0.seq,
            timestamp: $0.timestampMillis, eventType: $0.typeTag, payload: $0.payload,
            chain: $0.chain)
        }))
  }

  public func eventsToPush(
    for conversationID: ConversationID, device: String, after seq: Int64
  ) throws -> [EventRecord] {
    try store.eventsToPush(conversationId: conversationID.rawValue, device: device, after: seq)
      .map(EventRecord.init)
  }

  @discardableResult
  public func repairInterruptedConversations(
    limitedTo scope: [ConversationID]? = nil
  ) throws -> [ConversationID] {
    try store.repairInterrupted(
      cutOff: Self.cutOff, noReply: Self.noReply, limitedTo: scope?.map(\.rawValue)
    ).map { ConversationID($0) }
  }

  static var cutOff: String {
    String(
      localized:
        "This response was cut off: Whelk closed while it was streaming. What arrived is saved; regenerate to try again.",
      bundle: .module,
      comment: "Shown on a reply that was still streaming when the app was killed."
    )
  }

  static var noReply: String {
    String(
      localized: "Whelk closed before the model replied. Tap Retry to ask again.",
      bundle: .module,
      comment: "Shown on a turn where the app was killed before the reply started."
    )
  }

  public func exportArchive(passphrase: String) throws -> Data {
    try store.exportArchive(passphrase: passphrase)
  }

  public func importArchive(_ sealed: Data, passphrase: String) throws -> ArchiveImportSummary {
    try store.importArchive(
      sealed: sealed, passphrase: passphrase, cutOff: Self.cutOff, noReply: Self.noReply)
  }

  public func exportMarkdown(for conversationID: ConversationID, title: String) throws -> String {
    let markdown = try store.exportMarkdown(
      conversationId: conversationID.rawValue,
      title: title,
      labels: SpeakerLabels(
        user: String(
          localized: "You",
          bundle: .module,
          comment: "Names the person in an exported transcript."
        ),
        assistant: String(
          localized: "Assistant",
          bundle: .module,
          comment:
            "Names the model in an exported transcript, when the message records no model name."
        ),
        system: String(
          localized: "System",
          bundle: .module,
          comment: "Names a system message in an exported transcript."
        ),
        toolResult: String(
          localized: "Result",
          bundle: .module,
          comment: "Labels a tool's output in an exported transcript."
        )
      )
    )
    guard !markdown.isEmpty else {
      throw LogDecodeError(detail: "whelk-record refused the event log")
    }
    return markdown
  }

  public func exportJSON(for conversationID: ConversationID, title: String) throws -> String {
    let json = try store.exportJson(conversationId: conversationID.rawValue, title: title)
    guard !json.isEmpty else {
      throw LogDecodeError(detail: "whelk-record refused the event log")
    }
    return json
  }

  public func sealedRows(for conversationID: ConversationID) throws -> [SealedRow] {
    try store.sealedRows(conversationId: conversationID.rawValue)
  }

  public func sealReport(for conversationID: ConversationID) throws -> SealReport {
    try store.sealReport(conversationId: conversationID.rawValue)
  }

  public func recordSeal(for conversationID: ConversationID) throws -> Seal? {
    try store.recordSeal(conversationId: conversationID.rawValue)
  }

  public func putSeal(_ seal: Seal, for conversationID: ConversationID) throws {
    try store.putSeal(conversationId: conversationID.rawValue, seal: seal)
  }

  public func events(for conversationID: ConversationID, after cursor: EventCursor? = nil) throws
    -> [EventRecord]
  {
    try store.events(conversationId: conversationID.rawValue, after: cursor).map(EventRecord.init)
  }

  public func conversationsWithQueuedPrompts() throws -> [ConversationID] {
    try store.conversationsWithQueuedPrompts().map { ConversationID($0) }
  }

  public func queueEvents(for conversationID: ConversationID) throws -> [SessionEvent] {
    let decoder = JSONDecoder()
    return try store.queuePayloads(conversationId: conversationID.rawValue).map {
      try decoder.decode(SessionEvent.self, from: Data($0.utf8))
    }
  }

  public func allEvents() throws -> [EventRecord] {
    try store.allEvents().map(EventRecord.init)
  }

  public func artifacts() throws -> [Artifact] {
    try store.artifacts(
      untitled: String(
        localized: "Untitled artifact",
        bundle: .module,
        comment: "Name for an HTML artifact that carries no title or heading."
      )
    ).map { artifact in
      Artifact(
        conversationID: ConversationID(artifact.conversationId),
        messageID: MessageID(artifact.messageId),
        index: Int(artifact.index),
        title: artifact.title,
        html: artifact.html,
        createdAt: Date(recordMillis: artifact.createdAtMs)
      )
    }
  }

  public func observeFinishedTurnCount() -> AsyncThrowingStream<Int, any Error> {
    let store = store
    return record.observe(
      when: { $0.touches("event") }, removingDuplicates: { $0 == $1 },
      read: { Int(try store.finishedTurnCount()) })
  }

  public func transcript(for conversationID: ConversationID) throws -> TranscriptState {
    try projector.reduce(try events(for: conversationID))
  }

  public struct LiveTurn: Sendable, Equatable {
    public var running: Bool
    public var pendingPermission: PermissionRequest?
    public var lastPermissionResolution: PermissionResolved?
    public var needsApproval: Bool { pendingPermission != nil }

    public init(
      running: Bool, pendingPermission: PermissionRequest?,
      lastPermissionResolution: PermissionResolved? = nil
    ) {
      self.running = running
      self.pendingPermission = pendingPermission
      self.lastPermissionResolution = lastPermissionResolution
    }
  }

  public func liveTurnState(for conversationID: ConversationID) throws -> LiveTurn {
    let state = try projector.reduce(try liveTail(for: conversationID))
    return LiveTurn(
      running: state.isStreaming, pendingPermission: state.pendingPermission,
      lastPermissionResolution: state.lastPermissionResolution)
  }

  public func liveTail(for conversationID: ConversationID) throws -> [EventRecord] {
    try store.liveTail(conversationId: conversationID.rawValue).map(EventRecord.init)
  }

  public func conversationsAskingPermission() throws -> [ConversationRecord] {
    try store.conversationsAskingPermission().map(ConversationRecord.init)
  }

  public func observeLastEventRow() -> AsyncThrowingStream<Int64, any Error> {
    let store = store
    return record.observe(
      when: { $0.touches("event") }, removingDuplicates: { $0 == $1 },
      read: { try store.lastEventRow() })
  }

  public func liveTranscript(for conversationID: ConversationID) -> LiveTranscript {
    LiveTranscript(conversationID: conversationID, record: record, projector: projector)
  }

  public func observeConversations() -> AsyncThrowingStream<[ConversationRecord], any Error> {
    let store = store
    return record.observe(
      when: { $0.listTouched },
      removingDuplicates: { $0.map(\.listed) == $1.map(\.listed) },
      read: { try store.conversations().map(ConversationRecord.init) })
  }

  public func observeConversation(id: ConversationID) -> AsyncThrowingStream<
    ConversationRecord?, any Error
  > {
    let store = store
    return record.observe(
      when: { $0.touches("conversation", conversation: id) }, removingDuplicates: { $0 == $1 },
      read: { try store.conversation(id: id.rawValue).map(ConversationRecord.init) })
  }
}

public struct RemoteEvent: Sendable, Equatable {
  public let conversationID: ConversationID
  public let device: String
  public let seq: Int64
  public let timestampMillis: Int64
  public let typeTag: String
  public let payload: String
  public let chain: String

  public init(
    conversationID: ConversationID, device: String, seq: Int64, timestampMillis: Int64,
    typeTag: String, payload: String, chain: String
  ) {
    self.conversationID = conversationID
    self.device = device
    self.seq = seq
    self.timestampMillis = timestampMillis
    self.typeTag = typeTag
    self.payload = payload
    self.chain = chain
  }
}
