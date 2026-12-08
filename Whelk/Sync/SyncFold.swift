import Foundation
import WhelkKit

enum SyncFold {
  struct Body: Codable {
    let t: Int64
    let type: String
    let payload: String
    let chain: String
  }

  enum FoldError: Error {
    case keyInvalid
  }

  static func syncAll(
    store: ConversationStore,
    presets: PresetStore,
    baseURL: URL,
    token: String?,
    syncKey: Data,
    device: String,
    defaults: UserDefaults = .standard,
    urlSession: URLSession? = nil
  ) async throws {
    _ = try await pushAll(
      store: store, presets: presets, baseURL: baseURL, token: token, syncKey: syncKey,
      device: device, defaults: defaults, urlSession: urlSession)
    _ = try await pullWait(
      store: store, presets: presets, baseURL: baseURL, token: token, syncKey: syncKey,
      wait: 0, defaults: defaults, urlSession: urlSession)
  }

  @discardableResult
  static func pushAll(
    store: ConversationStore,
    presets: PresetStore,
    baseURL: URL,
    token: String?,
    syncKey: Data,
    device: String,
    defaults: UserDefaults = .standard,
    urlSession: URLSession? = nil
  ) async throws -> UInt32 {
    guard let space = syncSpaceId(syncKey: syncKey) else { throw FoldError.keyInvalid }
    FieldSync.note(conversations: store, presets: presets, defaults: defaults, device: device)
    try await pushFields(
      baseURL: baseURL, token: token, syncKey: syncKey, device: device, space: space,
      defaults: defaults, urlSession: urlSession)

    for conversation in try store.conversations() {
      let marker = "sync.pushed.\(space).\(conversation.id.rawValue)"
      let pushedThrough = Int64(defaults.string(forKey: marker) ?? "") ?? -1
      var events: [(seq: UInt64, plaintext: Data)] = []
      var highest = pushedThrough
      for record in try store.eventsToPush(
        for: conversation.id, device: device, after: pushedThrough)
      {
        let body = Body(
          t: Int64((record.timestamp.timeIntervalSince1970 * 1000).rounded()),
          type: record.event.typeTag, payload: record.payloadJSON, chain: record.chain)
        guard let plaintext = try? JSONEncoder().encode(body) else { continue }
        events.append((UInt64(record.seq), plaintext))
        highest = max(highest, record.seq)
      }
      guard !events.isEmpty else { continue }
      try await SyncEngine.push(
        baseURL: baseURL, token: token, syncKey: syncKey, conversation: conversation.id.rawValue,
        device: device, events: events, urlSession: urlSession)
      defaults.set(String(highest), forKey: marker)
    }
    return pendingToSend(
      store: store, syncKey: syncKey, device: device, defaults: defaults)
  }

  @discardableResult
  static func pullWait(
    store: ConversationStore,
    presets: PresetStore,
    baseURL: URL,
    token: String?,
    syncKey: Data,
    wait: UInt64,
    defaults: UserDefaults = .standard,
    urlSession: URLSession? = nil
  ) async throws -> UInt32 {
    guard let space = syncSpaceId(syncKey: syncKey) else { throw FoldError.keyInvalid }
    let cursorKey = "sync.cursor.\(space)"
    var applied: UInt32 = 0
    while true {
      let folded = try await drain(
        store: store, presets: presets, baseURL: baseURL, token: token, syncKey: syncKey,
        cursorKey: cursorKey, wait: 0, defaults: defaults, urlSession: urlSession)
      applied += folded.applied
      if !folded.more { break }
    }
    if wait > 0 {
      let folded = try await drain(
        store: store, presets: presets, baseURL: baseURL, token: token, syncKey: syncKey,
        cursorKey: cursorKey, wait: wait, defaults: defaults, urlSession: urlSession)
      applied += folded.applied
    }
    return applied
  }

  private static func drain(
    store: ConversationStore,
    presets: PresetStore,
    baseURL: URL,
    token: String?,
    syncKey: Data,
    cursorKey: String,
    wait: UInt64,
    defaults: UserDefaults,
    urlSession: URLSession?
  ) async throws -> (applied: UInt32, more: Bool) {
    let cursor = UInt64(defaults.string(forKey: cursorKey) ?? "") ?? 0
    let page = try await SyncEngine.pull(
      baseURL: baseURL, token: token, syncKey: syncKey, since: cursor, wait: wait,
      urlSession: urlSession)
    if page.segments.isEmpty {
      if page.next != cursor { defaults.set(String(page.next), forKey: cursorKey) }
      return (0, false)
    }
    var fields: [FieldWrite] = []
    var events: [RemoteEvent] = []
    for segment in page.segments {
      if segment.conversation == syncFieldsConversation() {
        if let write = decodeFieldWrite(
          plaintext: segment.plaintext, device: segment.device, seq: segment.seq)
        {
          fields.append(write)
        }
        continue
      }
      guard let body = try? JSONDecoder().decode(Body.self, from: segment.plaintext) else {
        continue
      }
      events.append(
        RemoteEvent(
          conversationID: ConversationID(segment.conversation), device: segment.device,
          seq: Int64(segment.seq), timestampMillis: body.t, typeTag: body.type,
          payload: body.payload, chain: body.chain))
    }
    try store.applyRemoteEvents(events)
    try FieldSync.merge(fields, conversations: store, presets: presets, defaults: defaults)
    defaults.set(String(page.next), forKey: cursorKey)
    return (UInt32(page.segments.count), page.segments.count >= 500 && page.next != cursor)
  }

  static func pendingToSend(
    store: ConversationStore,
    syncKey: Data,
    device: String,
    defaults: UserDefaults = .standard
  ) -> UInt32 {
    guard let space = syncSpaceId(syncKey: syncKey) else { return 0 }
    let fieldMarker = "sync.fields.pushed.\(space)"
    let fieldThrough = UInt64(defaults.string(forKey: fieldMarker) ?? "") ?? 0
    var pending = UInt32(
      syncFieldsUnpushed(
        ledger: defaults.string(forKey: FieldSync.ledgerKey) ?? "", device: device,
        after: fieldThrough
      ).count)
    for conversation in (try? store.conversations()) ?? [] {
      let marker = "sync.pushed.\(space).\(conversation.id.rawValue)"
      let through = Int64(defaults.string(forKey: marker) ?? "") ?? -1
      let rows =
        (try? store.eventsToPush(for: conversation.id, device: device, after: through)) ?? []
      pending += UInt32(rows.count)
    }
    return pending
  }

  private static func pushFields(
    baseURL: URL,
    token: String?,
    syncKey: Data,
    device: String,
    space: String,
    defaults: UserDefaults,
    urlSession: URLSession?
  ) async throws {
    let marker = "sync.fields.pushed.\(space)"
    let pushedThrough = UInt64(defaults.string(forKey: marker) ?? "") ?? 0
    let writes = syncFieldsUnpushed(
      ledger: defaults.string(forKey: FieldSync.ledgerKey) ?? "", device: device,
      after: pushedThrough)
    guard let highest = writes.map(\.seq).max() else { return }
    try await SyncEngine.push(
      baseURL: baseURL, token: token, syncKey: syncKey, conversation: syncFieldsConversation(),
      device: device, events: writes.map { (seq: $0.seq, plaintext: encodeFieldWrite(write: $0)) },
      urlSession: urlSession)
    defaults.set(String(highest), forKey: marker)
  }
}
