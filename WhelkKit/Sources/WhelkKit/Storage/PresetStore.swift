import Foundation

public struct PresetRecord: Codable, Sendable, Equatable, Identifiable {
  public var id: PresetID
  public var name: String
  public var systemPrompt: String
  public var serverID: ServerID?
  public var modelID: String?
  public var connectorIDs: [String]
  public var author: String?
  public var createdAt: Date
  public var origin: String?
  public var fingerprint: String?
  public var signedBy: String?
  public var signature: String?
  public var exportedAt: Date?

  public init(
    id: PresetID = .generate(),
    name: String,
    systemPrompt: String = "",
    serverID: ServerID? = nil,
    modelID: String? = nil,
    connectorIDs: [String] = [],
    author: String? = nil,
    createdAt: Date = Date(),
    origin: String? = nil,
    fingerprint: String? = nil,
    signedBy: String? = nil,
    signature: String? = nil,
    exportedAt: Date? = nil
  ) {
    self.id = id
    self.name = name
    self.systemPrompt = systemPrompt
    self.serverID = serverID
    self.modelID = modelID
    self.connectorIDs = connectorIDs
    self.author = author
    self.createdAt = createdAt
    self.origin = origin
    self.fingerprint = fingerprint
    self.signedBy = signedBy
    self.signature = signature
    self.exportedAt = exportedAt
  }
}

extension PresetRecord {
  init(_ row: PresetRow) {
    self.init(
      id: PresetID(row.id),
      name: row.name,
      systemPrompt: row.systemPrompt,
      serverID: row.serverId.map { ServerID($0) },
      modelID: row.modelId,
      connectorIDs: row.connectorIds,
      author: row.author,
      createdAt: Date(recordMillis: row.createdAt),
      origin: row.origin,
      fingerprint: row.fingerprint,
      signedBy: row.signedBy,
      signature: row.signature,
      exportedAt: row.exportedAt.map { Date(timeIntervalSince1970: Double($0)) }
    )
  }

  var row: PresetRow {
    PresetRow(
      id: id.rawValue,
      name: name,
      systemPrompt: systemPrompt,
      serverId: serverID?.rawValue,
      modelId: modelID,
      connectorIds: connectorIDs,
      author: author,
      createdAt: createdAt.recordMillis,
      origin: origin,
      fingerprint: fingerprint,
      signedBy: signedBy,
      signature: signature,
      exportedAt: exportedAt.map { Int64($0.timeIntervalSince1970) }
    )
  }
}

public struct SharedPreset: Codable, Sendable, Equatable {
  public var version: Int
  public var name: String
  public var systemPrompt: String
  public var modelID: String?
  public var connectorIDs: [String]
  public var author: String?
  public var exportedAt: Date
  public var origin: String?
  public var fingerprint: String?
  public var signedBy: String?
  public var signature: String?

  public static let currentVersion = 1

  enum CodingKeys: String, CodingKey {
    case version, name, author
    case systemPrompt = "system_prompt"
    case modelID = "model_id"
    case connectorIDs = "connector_ids"
    case exportedAt = "exported_at"
    case origin, fingerprint, signature
    case signedBy = "signed_by"
  }

  private enum LegacyKeys: String, CodingKey {
    case systemPrompt, modelID, connectorIDs, exportedAt
  }

  public init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    let legacy = try decoder.container(keyedBy: LegacyKeys.self)
    version = try container.decode(Int.self, forKey: .version)
    name = try container.decode(String.self, forKey: .name)
    author = try container.decodeIfPresent(String.self, forKey: .author)
    guard
      let prompt =
        try container.decodeIfPresent(String.self, forKey: .systemPrompt)
        ?? legacy.decodeIfPresent(String.self, forKey: .systemPrompt)
    else {
      throw DecodingError.keyNotFound(
        CodingKeys.systemPrompt,
        DecodingError.Context(
          codingPath: decoder.codingPath,
          debugDescription: "A preset carries a system prompt, and this file has none."
        )
      )
    }
    systemPrompt = prompt
    modelID =
      try container.decodeIfPresent(String.self, forKey: .modelID)
      ?? legacy.decodeIfPresent(String.self, forKey: .modelID)
    connectorIDs =
      try container.decodeIfPresent([String].self, forKey: .connectorIDs)
      ?? legacy.decodeIfPresent([String].self, forKey: .connectorIDs)
      ?? []
    let legacySeconds = (try? legacy.decodeIfPresent(Double.self, forKey: .exportedAt)) ?? nil
    let legacyText = (try? legacy.decodeIfPresent(String.self, forKey: .exportedAt)) ?? nil
    if let seconds = try container.decodeIfPresent(Double.self, forKey: .exportedAt) {
      exportedAt = Date(timeIntervalSince1970: seconds)
    } else if let legacySeconds {
      exportedAt = Date(timeIntervalSince1970: legacySeconds)
    } else if let legacyText, let parsed = ISO8601DateFormatter().date(from: legacyText) {
      exportedAt = parsed
    } else {
      exportedAt = Date(timeIntervalSince1970: 0)
    }
    origin = try container.decodeIfPresent(String.self, forKey: .origin)
    fingerprint = try container.decodeIfPresent(String.self, forKey: .fingerprint)
    signedBy = try container.decodeIfPresent(String.self, forKey: .signedBy)
    signature = try container.decodeIfPresent(String.self, forKey: .signature)
  }

  public func encode(to encoder: any Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(version, forKey: .version)
    try container.encode(name, forKey: .name)
    try container.encode(systemPrompt, forKey: .systemPrompt)
    try container.encodeIfPresent(modelID, forKey: .modelID)
    try container.encode(connectorIDs, forKey: .connectorIDs)
    try container.encodeIfPresent(author, forKey: .author)
    try container.encode(Int(exportedAt.timeIntervalSince1970), forKey: .exportedAt)
    try container.encodeIfPresent(origin, forKey: .origin)
    try container.encodeIfPresent(fingerprint, forKey: .fingerprint)
    try container.encodeIfPresent(signedBy, forKey: .signedBy)
    try container.encodeIfPresent(signature, forKey: .signature)
  }

  public init(
    version: Int = SharedPreset.currentVersion,
    name: String,
    systemPrompt: String,
    modelID: String? = nil,
    connectorIDs: [String] = [],
    author: String? = nil,
    exportedAt: Date = Date(),
    origin: String? = nil,
    fingerprint: String? = nil,
    signedBy: String? = nil,
    signature: String? = nil
  ) {
    self.version = version
    self.name = name
    self.systemPrompt = systemPrompt
    self.modelID = modelID
    self.connectorIDs = connectorIDs
    self.author = author
    self.exportedAt = exportedAt
    self.origin = origin
    self.fingerprint = fingerprint
    self.signedBy = signedBy
    self.signature = signature
  }
}

public enum PresetImportError: Error, Equatable {
  case malformed
  case unsupportedVersion(Int)

  public var userMessage: String {
    switch self {
    case .malformed:
      return String(
        localized: "That doesn't look like a Whelk preset file.",
        bundle: .module,
        comment: "Shown when an imported preset file can't be decoded."
      )
    case .unsupportedVersion:
      return String(
        localized: "That preset is from a newer version of Whelk. Update the app to use it.",
        bundle: .module,
        comment: "Shown when a preset file's version is newer than this build understands."
      )
    }
  }
}

public final class PresetStore: Sendable {
  public static let didChange = Notification.Name("app.whelk.presets.didChange")

  private let record: WhelkRecord

  public init(record: WhelkRecord) {
    self.record = record
  }

  public func presets() throws -> [PresetRecord] {
    try record.store.presets().map(PresetRecord.init)
  }

  public func preset(id: PresetID) throws -> PresetRecord? {
    try record.store.preset(id: id.rawValue).map(PresetRecord.init)
  }

  public func save(_ preset: PresetRecord) throws {
    try record.store.savePreset(preset: preset.row)
    NotificationCenter.default.post(name: Self.didChange, object: self)
  }

  public func delete(id: PresetID) throws {
    try record.store.deletePreset(id: id.rawValue)
    NotificationCenter.default.post(name: Self.didChange, object: self)
  }

  public func exportable(_ preset: PresetRecord, now: Date = Date()) -> SharedPreset {
    SharedPreset(
      name: preset.name,
      systemPrompt: preset.systemPrompt,
      modelID: preset.modelID,
      connectorIDs: preset.connectorIDs,
      author: preset.author,
      exportedAt: preset.exportedAt ?? Self.wholeSecond(now),
      origin: preset.origin,
      fingerprint: preset.fingerprint,
      signedBy: preset.signedBy,
      signature: preset.signature
    )
  }

  static func wholeSecond(_ date: Date) -> Date {
    Date(timeIntervalSince1970: date.timeIntervalSince1970.rounded(.towardZero))
  }

  @discardableResult
  public func encode(
    _ preset: PresetRecord,
    stamp: (SharedPreset) -> SharedPreset,
    now: Date = Date()
  ) throws -> Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    return try encoder.encode(stampedForSharing(preset, stamp: stamp, now: now))
  }

  public func stampedForSharing(
    _ preset: PresetRecord,
    stamp: (SharedPreset) -> SharedPreset,
    now: Date = Date()
  ) throws -> SharedPreset {
    let stamped = stamp(exportable(preset, now: now))
    if preset.fingerprint == nil, stamped.fingerprint != nil {
      try record.store.recordPresetStamp(
        id: preset.id.rawValue,
        stamp: WhelkCore.SharedPreset(
          version: UInt32(stamped.version), name: stamped.name,
          systemPrompt: stamped.systemPrompt, modelId: stamped.modelID,
          connectorIds: stamped.connectorIDs, author: stamped.author,
          exportedAt: Int64(stamped.exportedAt.timeIntervalSince1970), origin: stamped.origin,
          fingerprint: stamped.fingerprint, signedBy: stamped.signedBy,
          signature: stamped.signature))
      NotificationCenter.default.post(name: Self.didChange, object: self)
    }
    return stamped
  }

  public func decode(_ data: Data) throws -> SharedPreset {
    let decoder = JSONDecoder()

    if let peek = try? decoder.decode(VersionPeek.self, from: data),
      peek.version > SharedPreset.currentVersion
    {
      throw PresetImportError.unsupportedVersion(peek.version)
    }
    guard let shared = try? decoder.decode(SharedPreset.self, from: data) else {
      throw PresetImportError.malformed
    }
    return shared
  }

  private struct VersionPeek: Decodable {
    let version: Int
  }

  @discardableResult
  public func importPreset(
    _ shared: SharedPreset,
    arrivedAs origin: String
  ) throws -> PresetRecord {
    let record = PresetRecord(
      name: shared.name,
      systemPrompt: shared.systemPrompt,
      serverID: nil,
      modelID: shared.modelID,
      connectorIDs: shared.connectorIDs,
      author: shared.author,
      origin: origin,
      fingerprint: shared.fingerprint,
      signedBy: shared.signedBy,
      signature: shared.signature,
      exportedAt: shared.fingerprint == nil ? nil : shared.exportedAt
    )
    try save(record)
    return record
  }
}

public enum PresetArrival {
  public static let url = "url"
  public static let team = "team"
  public static let handMade = "hand_made"
}
