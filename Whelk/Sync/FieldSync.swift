import Foundation
import WhelkKit

enum FieldSync {
  static let ledgerKey = "sync.fields"
  private static let lock = NSLock()

  static func state(conversations: ConversationStore, presets: PresetStore, defaults: UserDefaults)
    -> SyncedState
  {
    let settings = syncedSettingKeys().compactMap { key in
      defaults.string(forKey: key).map { SyncedSetting(key: key, value: $0) }
    }
    let synced = ((try? presets.presets()) ?? []).map { record in
      SyncedPreset(
        id: record.id.rawValue, name: record.name, systemPrompt: record.systemPrompt,
        modelId: record.modelID, connectorIds: record.connectorIDs, author: record.author,
        createdAt: Int64((record.createdAt.timeIntervalSince1970 * 1000).rounded()),
        origin: record.origin, fingerprint: record.fingerprint, signedBy: record.signedBy,
        signature: record.signature,
        exportedAt: record.exportedAt.map { Int64($0.timeIntervalSince1970) })
    }
    let titles = ((try? conversations.conversations()) ?? []).compactMap {
      record -> SyncedTitle? in
      ConversationStore.isUntitled(record.title)
        ? nil : SyncedTitle(conversationId: record.id.rawValue, title: record.title)
    }
    return SyncedState(settings: settings, presets: synced, removedPresets: [], titles: titles)
  }

  static func note(
    conversations: ConversationStore, presets: PresetStore, defaults: UserDefaults, device: String,
    now: Date = Date()
  ) {
    lock.lock()
    defer { lock.unlock() }
    let ledger = defaults.string(forKey: ledgerKey) ?? ""
    let millis = Int64((now.timeIntervalSince1970 * 1000).rounded())
    if let next = syncFieldsNote(
      ledger: ledger,
      state: state(conversations: conversations, presets: presets, defaults: defaults), now: millis,
      device: device)
    {
      defaults.set(next, forKey: ledgerKey)
    }
  }

  static func merge(
    _ writes: [FieldWrite], conversations: ConversationStore, presets: PresetStore,
    defaults: UserDefaults
  ) throws {
    lock.lock()
    defer { lock.unlock() }
    guard !writes.isEmpty,
      let next = syncFieldsMerge(
        ledger: defaults.string(forKey: ledgerKey) ?? "", incoming: writes)
    else { return }
    defaults.set(next, forKey: ledgerKey)
    try apply(
      syncFieldsState(ledger: next), conversations: conversations, presets: presets,
      defaults: defaults)
  }

  private static func apply(
    _ state: SyncedState, conversations: ConversationStore, presets: PresetStore,
    defaults: UserDefaults
  ) throws {
    for setting in state.settings where defaults.string(forKey: setting.key) != setting.value {
      defaults.set(setting.value, forKey: setting.key)
    }
    for synced in state.presets {
      let id = PresetID(synced.id)
      let held = try presets.preset(id: id)
      let record = PresetRecord(
        id: id, name: synced.name, systemPrompt: synced.systemPrompt, serverID: held?.serverID,
        modelID: synced.modelId, connectorIDs: synced.connectorIds, author: synced.author,
        createdAt: Date(timeIntervalSince1970: Double(synced.createdAt) / 1000),
        origin: synced.origin, fingerprint: synced.fingerprint, signedBy: synced.signedBy,
        signature: synced.signature,
        exportedAt: synced.exportedAt.map { Date(timeIntervalSince1970: TimeInterval($0)) })
      if held != record { try presets.save(record) }
    }
    for id in state.removedPresets where try presets.preset(id: PresetID(id)) != nil {
      try presets.delete(id: PresetID(id))
    }
    for synced in state.titles {
      let id = ConversationID(synced.conversationId)
      if let held = try conversations.conversation(id: id), held.title != synced.title {
        try conversations.setTitle(synced.title, id: id)
      }
    }
  }
}
