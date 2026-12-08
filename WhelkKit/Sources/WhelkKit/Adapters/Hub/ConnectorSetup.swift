import Foundation

public struct SetupField: Equatable, Sendable, Identifiable {
  public let setting: String
  public let label: String
  public let secret: Bool
  public let placeholder: String
  public let choices: [String]
  public let isSet: Bool

  public var id: String { setting }
}

public struct ConnectorSetup: Equatable, Sendable, Identifiable {
  public enum Flow: String, Sendable {
    case settings
    case githubToken = "github_token"
    case oauth, browser
  }

  public enum State: String, Sendable {
    case ready
    case needsSetup = "needs_setup"
    case needsAuth = "needs_auth"
    case broken
  }

  public let id: String
  public let displayName: String
  public let badged: Bool
  public let flow: Flow
  public let checkable: Bool
  public let state: State
  public let reason: String?
  public let needsNode: Bool
  public let guide: [String]
  public let fields: [SetupField]
}

public struct ConnectorSetupList: Equatable, Sendable {
  public let connectors: [ConnectorSetup]
  public let nodePresent: Bool

  public static func parse(body: String) -> ConnectorSetupList? {
    guard let wire = try? JSONDecoder().decode(Wire.self, from: Data(body.utf8)) else {
      return nil
    }
    return ConnectorSetupList(
      connectors: wire.connectors.map { connector in
        ConnectorSetup(
          id: connector.id, displayName: connector.displayName ?? connector.id,
          badged: connector.badged ?? false,
          flow: ConnectorSetup.Flow(rawValue: connector.flow ?? "") ?? .settings,
          checkable: connector.checkable ?? false,
          state: ConnectorSetup.State(rawValue: connector.state ?? "") ?? .broken,
          reason: connector.reason.flatMap { $0.isEmpty ? nil : $0 },
          needsNode: connector.needsNode ?? false, guide: connector.guide ?? [],
          fields: (connector.fields ?? []).map { field in
            SetupField(
              setting: field.setting, label: field.label ?? field.setting,
              secret: field.secret ?? false, placeholder: field.placeholder ?? "",
              choices: field.choices ?? [], isSet: field.set ?? false)
          })
      },
      nodePresent: wire.nodePresent ?? false)
  }

  private struct Wire: Decodable {
    struct Field: Decodable {
      let setting: String
      let label: String?
      let secret: Bool?
      let placeholder: String?
      let choices: [String]?
      let set: Bool?
    }
    struct Connector: Decodable {
      let id: String
      let displayName: String?
      let badged: Bool?
      let flow: String?
      let checkable: Bool?
      let state: String?
      let reason: String?
      let needsNode: Bool?
      let guide: [String]?
      let fields: [Field]?

      enum CodingKeys: String, CodingKey {
        case id, badged, flow, checkable, state, reason, guide, fields
        case displayName = "display_name"
        case needsNode = "needs_node"
      }
    }
    let connectors: [Connector]
    let nodePresent: Bool?

    enum CodingKeys: String, CodingKey {
      case connectors
      case nodePresent = "node_present"
    }
  }
}

public struct ConnectorCheckResult: Equatable, Sendable {
  public let ok: Bool
  public let detail: String
}

public struct BrowserReport: Equatable, Sendable {
  public let browser: String?
  public let node: Bool
  public let safaridriver: Bool
}

public struct MemoryEntry: Equatable, Sendable, Identifiable {
  public let id: UInt64
  public let text: String
  public let tags: [String]
  public let parentID: UInt64?
  public let createdAt: Int64

  public init(id: UInt64, text: String, tags: [String], parentID: UInt64?, createdAt: Int64) {
    self.id = id
    self.text = text
    self.tags = tags
    self.parentID = parentID
    self.createdAt = createdAt
  }
}

public struct BrainEpisode: Equatable, Sendable, Identifiable {
  public let uuid: String
  public let text: String
  public let label: String

  public var id: String { uuid }

  public init(uuid: String, text: String, label: String) {
    self.uuid = uuid
    self.text = text
    self.label = label
  }
}

public struct StyleProfileView: Equatable, Sendable {
  public let enabled: Bool
  public let profile: String?
  public let builtAt: String?
  public let sampleSize: Int
  public let edited: Bool

  public init(
    enabled: Bool, profile: String?, builtAt: String?, sampleSize: Int, edited: Bool
  ) {
    self.enabled = enabled
    self.profile = profile
    self.builtAt = builtAt
    self.sampleSize = sampleSize
    self.edited = edited
  }
}

public struct AdminMcpServer: Equatable, Sendable, Identifiable {
  public let id: String
  public let url: String
  public let seats: Bool
  public let hasBearer: Bool
  public let healthy: Bool
  public let problem: String?

  public static func parse(body: String) -> [AdminMcpServer]? {
    guard let wire = try? JSONDecoder().decode(Wire.self, from: Data(body.utf8)) else {
      return nil
    }
    return wire.servers.map {
      AdminMcpServer(
        id: $0.id, url: $0.url ?? "", seats: $0.seats ?? false, hasBearer: $0.hasBearer ?? false,
        healthy: $0.healthy ?? false, problem: $0.problem.flatMap { $0.isEmpty ? nil : $0 })
    }
  }

  private struct Wire: Decodable {
    struct Server: Decodable {
      let id: String
      let url: String?
      let seats: Bool?
      let hasBearer: Bool?
      let healthy: Bool?
      let problem: String?

      enum CodingKeys: String, CodingKey {
        case id, url, seats, healthy, problem
        case hasBearer = "has_bearer"
      }
    }
    let servers: [Server]
  }
}

public struct ConnectorSetupClient: Sendable {
  public static func operatorList(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> ConnectorSetupList? {
    do {
      let body = try await ServerModelsClient.send(
        "GET", "admin/connectors", body: nil, baseURL: baseURL, token: token,
        urlSession: urlSession, timeout: timeout)
      guard let list = ConnectorSetupList.parse(body: body) else {
        throw AdapterError.serverAnswerUnreadable
      }
      return list
    } catch AdapterError.http(let status, _)
      where ServerModelsClient.notOperatorStatuses.contains(status)
    {
      return nil
    }
  }

  public static func currentValues(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [String: String] {
    let body = try await ServerModelsClient.send(
      "GET", "admin/settings", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    return settingValues(body: body)
  }

  public static func save(
    _ changes: [String: String], baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "POST", "admin/settings", body: ServerModelsClient.jsonString(changes), baseURL: baseURL,
      token: token, urlSession: urlSession, timeout: timeout)
  }

  public static func check(
    id: String, fields: [String: String], baseURL: URL, token: String?,
    urlSession: URLSession? = nil, timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> ConnectorCheckResult {
    let body = try await ServerModelsClient.send(
      "POST", "admin/connectors/\(id)/check", body: ServerModelsClient.jsonString(fields),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    let wire = try? JSONDecoder().decode(CheckWire.self, from: Data(body.utf8))
    guard let wire else { throw AdapterError.serverAnswerUnreadable }
    return ConnectorCheckResult(ok: wire.ok ?? false, detail: wire.detail ?? "")
  }

  public static func connectGitHub(
    githubToken: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "POST", "admin/connectors/github/token",
      body: ServerModelsClient.jsonString(["token": githubToken]), baseURL: baseURL,
      token: token, urlSession: urlSession, timeout: timeout)
  }

  public static func detectBrowser(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> BrowserReport {
    let body = try await ServerModelsClient.send(
      "GET", "admin/connectors/browser/detect", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(BrowserWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return BrowserReport(
      browser: wire.browser.flatMap { $0.isEmpty ? nil : $0 }, node: wire.node ?? false,
      safaridriver: wire.safaridriver ?? false)
  }

  public static func memoryEntries(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [MemoryEntry] {
    let body = try await ServerModelsClient.send(
      "GET", "admin/connectors/memory/entries", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(MemoryEntriesWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.entries.map {
      MemoryEntry(
        id: $0.id, text: $0.text, tags: $0.tags ?? [], parentID: $0.parentId,
        createdAt: $0.createdAt ?? 0)
    }
  }

  public static func forgetMemory(
    id: UInt64, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [UInt64] {
    let body = try await ServerModelsClient.send(
      "DELETE", "admin/connectors/memory/entries/\(id)", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(MemoryForgetWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.removed
  }

  private struct MemoryEntriesWire: Decodable {
    let entries: [Row]
    struct Row: Decodable {
      let id: UInt64
      let text: String
      let tags: [String]?
      let parentId: UInt64?
      let createdAt: Int64?
      enum CodingKeys: String, CodingKey {
        case id, text, tags
        case parentId = "parent_id"
        case createdAt = "created_at"
      }
    }
  }

  private struct MemoryForgetWire: Decodable {
    let removed: [UInt64]
  }

  public static func brainEpisodes(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [BrainEpisode] {
    let body = try await ServerModelsClient.send(
      "GET", "admin/connectors/brain/episodes", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(BrainEpisodesWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.episodes.map {
      BrainEpisode(uuid: $0.uuid, text: $0.text ?? "", label: $0.label ?? "")
    }
  }

  public static func forgetBrainEpisode(
    uuid: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> String {
    let body = try await ServerModelsClient.send(
      "DELETE", "admin/connectors/brain/episodes/\(uuid)", body: nil, baseURL: baseURL,
      token: token, urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(BrainForgetWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.message ?? ""
  }

  private struct BrainEpisodesWire: Decodable {
    let episodes: [Row]
    struct Row: Decodable {
      let uuid: String
      let text: String?
      let label: String?
    }
  }

  public static func styleProfile(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> StyleProfileView {
    let body = try await ServerModelsClient.send(
      "GET", "admin/connectors/style-profile", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(StyleProfileWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return StyleProfileView(
      enabled: wire.enabled ?? false, profile: wire.profile, builtAt: wire.built_at,
      sampleSize: wire.sample_size ?? 0, edited: wire.edited ?? false)
  }

  public static func writeStyleProfile(
    profile: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "POST", "admin/connectors/style-profile",
      body: ServerModelsClient.jsonString(["profile": profile]), baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  public static func rebuildStyleProfile(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> Int {
    let body = try await ServerModelsClient.send(
      "POST", "admin/connectors/style-profile/rebuild", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(StyleRebuildWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.built ?? 0
  }

  public static func deleteStyleProfile(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "DELETE", "admin/connectors/style-profile", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  private struct StyleProfileWire: Decodable {
    let enabled: Bool?
    let profile: String?
    let built_at: String?
    let sample_size: Int?
    let edited: Bool?
  }

  private struct StyleRebuildWire: Decodable {
    let built: Int?
  }

  private struct BrainForgetWire: Decodable {
    let message: String?
  }

  public static func mcpServers(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [AdminMcpServer]? {
    do {
      let body = try await ServerModelsClient.send(
        "GET", "admin/mcp/servers", body: nil, baseURL: baseURL, token: token,
        urlSession: urlSession, timeout: timeout)
      guard let servers = AdminMcpServer.parse(body: body) else {
        throw AdapterError.serverAnswerUnreadable
      }
      return servers
    } catch AdapterError.http(let status, _)
      where ServerModelsClient.notOperatorStatuses.contains(status)
    {
      return nil
    }
  }

  public static func addMcpServer(
    id: String, url: String, bearer: String?, seats: Bool, baseURL: URL, token: String?,
    urlSession: URLSession? = nil, timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "POST", "admin/mcp/servers", body: addBody(id: id, url: url, bearer: bearer, seats: seats),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
  }

  public static func removeMcpServer(
    id: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "DELETE", "admin/mcp/servers/\(id)", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  public static func changes(
    for connector: ConnectorSetup, edited: [String: String]
  ) -> [String: String] {
    var changes: [String: String] = [:]
    for field in connector.fields {
      guard let value = edited[field.setting] else { continue }
      if field.secret && value.trimmingCharacters(in: .whitespaces).isEmpty { continue }
      changes[field.setting] = value
    }
    return changes
  }

  static func settingValues(body: String) -> [String: String] {
    guard let wire = try? JSONDecoder().decode(SettingsWire.self, from: Data(body.utf8)) else {
      return [:]
    }
    return Dictionary(
      wire.settings.compactMap { row in row.value.map { (row.name, $0) } },
      uniquingKeysWith: { first, _ in first })
  }

  static func addBody(id: String, url: String, bearer: String?, seats: Bool) -> String {
    var object: [String: Any] = ["id": id, "url": url, "seats": seats]
    if let bearer, !bearer.trimmingCharacters(in: .whitespaces).isEmpty {
      object["bearer"] = bearer
    }
    let data =
      (try? JSONSerialization.data(
        withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes])) ?? Data()
    return String(decoding: data, as: UTF8.self)
  }

  private struct CheckWire: Decodable {
    let ok: Bool?
    let detail: String?
  }

  private struct BrowserWire: Decodable {
    let browser: String?
    let node: Bool?
    let safaridriver: Bool?
  }

  private struct SettingsWire: Decodable {
    struct Row: Decodable {
      let name: String
      let value: String?
    }
    let settings: [Row]
  }
}
