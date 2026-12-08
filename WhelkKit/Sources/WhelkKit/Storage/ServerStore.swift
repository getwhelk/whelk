import Foundation
import Security

public enum ServerKind: String, Codable, Sendable, CaseIterable {
  case openAICompat = "openai_compat"
  case anthropic
  case onDevice = "on_device"

  case opencode
  case whelkHub = "whelk_daemon"
  case pi
  case acpDsh = "acp_dsh"

  public var isCloud: Bool { self == .anthropic }

  public var isOnDevice: Bool { self == .onDevice }

  public var isAgentBackend: Bool {
    switch self {
    case .opencode, .whelkHub, .pi, .acpDsh: true
    case .openAICompat, .anthropic, .onDevice: false
    }
  }

  public var isPairable: Bool {
    switch self {
    case .opencode, .whelkHub, .acpDsh: true
    case .pi, .openAICompat, .anthropic, .onDevice: false
    }
  }

  public var isChatBackend: Bool {
    switch self {
    case .openAICompat, .anthropic, .onDevice, .whelkHub: true
    case .opencode, .pi, .acpDsh: false
    }
  }

  public var displayName: String {
    switch self {
    case .openAICompat: "OpenAI-compatible"
    case .anthropic: "Anthropic"
    case .onDevice: "On device"
    case .opencode: "OpenCode"
    case .whelkHub: "Whelk Server"
    case .pi: "pi over SSH"
    case .acpDsh: "DeepSeek Harness"
    }
  }
}

extension ServerKind: Identifiable {
  public var id: String { rawValue }
}

extension ServerKind {
  /// A pairing code with no kind names a Whelk Server: the thing pairing is
  /// for. A code from a client old enough to omit the kind was made for one.
  public static func forPairing(wire: String?) -> ServerKind? {
    guard let wire else { return .whelkHub }
    return ServerKind(rawValue: wire)
  }
}

public enum ServerStoreError: Error, Sendable, Equatable {
  case noNetworkAdapter(ServerKind)
}

public struct ServerConfig: Sendable, Equatable, Codable, Identifiable {
  public var id: ServerID
  public var name: String
  public var baseURL: URL
  public var kind: ServerKind
  public var dialect: Dialect
  public var defaultModel: String?
  public var hasAPIKey: Bool
  public var cachedModels: [ModelInfo]
  public var workspace: String?
  public var sharedFrom: String?
  public var createdAt: Date

  public init(
    id: ServerID = .generate(),
    name: String,
    baseURL: URL,
    kind: ServerKind = .openAICompat,
    dialect: Dialect = .generic,
    defaultModel: String? = nil,
    hasAPIKey: Bool = false,
    cachedModels: [ModelInfo] = [],
    workspace: String? = nil,
    sharedFrom: String? = nil,
    createdAt: Date = Date()
  ) {
    self.id = id
    self.name = name
    self.baseURL = baseURL
    self.kind = kind
    self.dialect = dialect
    self.defaultModel = defaultModel
    self.hasAPIKey = hasAPIKey
    self.cachedModels = cachedModels
    self.workspace = workspace
    self.sharedFrom = sharedFrom
    self.createdAt = createdAt
  }
}

public protocol SecretStore: Sendable {
  func secret(for key: String) throws -> String?
  func setSecret(_ value: String?, for key: String) throws
}

public struct KeychainSecretStore: SecretStore {
  public var service: String
  public var migratesToNewDevices: Bool

  public init(service: String = "app.whelk.server-api-key", migratesToNewDevices: Bool = false) {
    self.service = service
    self.migratesToNewDevices = migratesToNewDevices
  }

  private var accessibility: CFString {
    migratesToNewDevices
      ? kSecAttrAccessibleAfterFirstUnlock
      : kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
  }

  func needsUpgrade(from current: String) -> Bool {
    current != (accessibility as String)
  }

  public func secret(for key: String) throws -> String? {
    var query = baseQuery(for: key)
    query[kSecReturnData as String] = true
    query[kSecReturnAttributes as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var result: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    guard status != errSecItemNotFound else { return nil }
    guard status == errSecSuccess,
      let item = result as? [String: Any],
      let data = item[kSecValueData as String] as? Data
    else {
      throw SecretStoreError.keychain(status)
    }
    upgradeAccessibility(of: item, for: key)
    return String(data: data, encoding: .utf8)
  }

  private func upgradeAccessibility(of item: [String: Any], for key: String) {
    guard let current = item[kSecAttrAccessible as String] as? String else { return }
    guard needsUpgrade(from: current) else { return }
    SecItemUpdate(
      baseQuery(for: key) as CFDictionary,
      [kSecAttrAccessible as String: accessibility] as CFDictionary
    )
  }

  public func setSecret(_ value: String?, for key: String) throws {
    let deleteStatus = SecItemDelete(baseQuery(for: key) as CFDictionary)
    guard deleteStatus == errSecSuccess || deleteStatus == errSecItemNotFound else {
      throw SecretStoreError.keychain(deleteStatus)
    }
    guard let value else { return }
    var query = baseQuery(for: key)
    query[kSecValueData as String] = Data(value.utf8)
    query[kSecAttrAccessible as String] = accessibility
    let status = SecItemAdd(query as CFDictionary, nil)
    guard status == errSecSuccess else {
      throw SecretStoreError.keychain(status)
    }
  }

  private func baseQuery(for key: String) -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: key,
      kSecUseDataProtectionKeychain as String: true,
    ]
  }
}

public enum SecretStoreError: Error, Sendable, Equatable {
  case keychain(OSStatus)
}

public final class InMemorySecretStore: SecretStore, @unchecked Sendable {
  private let lock = NSLock()
  private var values: [String: String] = [:]

  public init() {}

  public func secret(for key: String) throws -> String? {
    lock.withLock { values[key] }
  }

  public func setSecret(_ value: String?, for key: String) throws {
    lock.withLock { values[key] = value }
  }
}

public final class ServerStore: Sendable {
  private let record: WhelkRecord
  private let secrets: any SecretStore
  private let chatWire: any OpenAIChatWire
  private let anthropicWire: any AnthropicChatWire

  public init(
    record: WhelkRecord,
    secrets: any SecretStore,
    chatWire: any OpenAIChatWire = RustChatWire(),
    anthropicWire: any AnthropicChatWire = RustAnthropicWire()
  ) {
    self.record = record
    self.secrets = secrets
    self.chatWire = chatWire
    self.anthropicWire = anthropicWire
  }

  public func servers() throws -> [ServerConfig] {
    try record.store.servers().map(ServerConfig.init)
  }

  public func chatServers() throws -> [ServerConfig] {
    try servers().filter { $0.kind.isChatBackend }
  }

  public func agentServers() throws -> [ServerConfig] {
    try servers().filter { $0.kind.isAgentBackend }
  }

  public func defaultServer() throws -> ServerConfig? {
    Self.defaultServer(among: try servers())
  }

  public static func defaultServer(among servers: [ServerConfig]) -> ServerConfig? {
    servers.first { $0.kind == .whelkHub } ?? servers.first { $0.kind.isChatBackend }
  }

  @discardableResult
  public func adoptLegacyAgentServer(
    kind: ServerKind,
    urlText: String,
    name: String,
    defaultModel: String? = nil,
    workspace: String? = nil
  ) throws -> ServerConfig? {
    let trimmed = urlText.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, let url = URL(string: trimmed), url.scheme != nil else {
      return nil
    }
    let existing = try servers()
    guard
      !existing.contains(where: {
        $0.kind == kind && $0.baseURL.absoluteString == url.absoluteString
      })
    else {
      return nil
    }
    let config = ServerConfig(
      name: name,
      baseURL: url,
      kind: kind,
      defaultModel: defaultModel,
      workspace: workspace
    )
    try save(config, apiKey: nil)
    return config
  }

  public func server(id: ServerID) throws -> ServerConfig? {
    try record.store.server(id: id.rawValue).map(ServerConfig.init)
  }

  public func observeServers() -> AsyncThrowingStream<[ServerConfig], any Error> {
    observe { _ in true }
  }

  public func observeChatServers() -> AsyncThrowingStream<[ServerConfig], any Error> {
    observe { $0.kind.isChatBackend }
  }

  public func observeAgentServers() -> AsyncThrowingStream<[ServerConfig], any Error> {
    observe { $0.kind.isAgentBackend }
  }

  private func observe(
    _ include: @escaping @Sendable (ServerConfig) -> Bool
  ) -> AsyncThrowingStream<[ServerConfig], any Error> {
    let store = record.store
    return record.observe(
      when: { $0.touches("server") },
      read: { try store.servers().map(ServerConfig.init).filter(include) })
  }

  public func save(_ config: ServerConfig, apiKey: String?? = nil) throws {
    var toStore = config
    if let apiKey {
      try secrets.setSecret(apiKey, for: config.id.rawValue)
      toStore.hasAPIKey = apiKey?.isEmpty == false
    }
    try record.store.saveServer(server: toStore.row)
  }

  public func delete(id: ServerID) throws {
    try secrets.setSecret(nil, for: id.rawValue)
    try record.store.deleteServer(id: id.rawValue)
  }

  public func apiKey(for id: ServerID) throws -> String? {
    try secrets.secret(for: id.rawValue)
  }

  public func adapter(for config: ServerConfig, urlSession: URLSession? = nil) throws
    -> any InferenceAdapter
  {
    let key = try apiKey(for: config.id)
    switch config.kind {
    case .anthropic:
      return AnthropicCompatAdapter(
        baseURL: config.baseURL, apiKey: key, wire: anthropicWire, urlSession: urlSession)
    case .openAICompat:
      return OpenAICompatAdapter(
        baseURL: config.baseURL, apiKey: key, dialect: config.dialect, wire: chatWire,
        urlSession: urlSession)
    case .onDevice:
      throw ServerStoreError.noNetworkAdapter(.onDevice)
    case .whelkHub:
      return OpenAICompatAdapter(
        baseURL: config.baseURL, apiKey: key, dialect: .generic, wire: chatWire,
        urlSession: urlSession)
    case .opencode, .pi, .acpDsh:
      throw ServerStoreError.noNetworkAdapter(config.kind)
    }
  }
}

extension ServerConfig {
  init(_ row: ServerRow) {
    self.init(
      id: ServerID(row.id),
      name: row.name,
      baseURL: URL(string: row.baseUrl) ?? URL(fileURLWithPath: "/invalid"),
      kind: ServerKind(rawValue: row.kind) ?? .openAICompat,
      dialect: Dialect(rawValue: row.dialect) ?? .generic,
      defaultModel: row.defaultModel,
      hasAPIKey: row.hasApiKey,
      cachedModels: row.cachedModelsJson.flatMap {
        try? JSONDecoder().decode([ModelInfo].self, from: Data($0.utf8))
      } ?? [],
      workspace: row.workspace,
      sharedFrom: row.sharedFrom,
      createdAt: Date(recordMillis: row.createdAt)
    )
  }

  var row: ServerRow {
    ServerRow(
      id: id.rawValue,
      name: name,
      baseUrl: baseURL.absoluteString,
      kind: kind.rawValue,
      dialect: dialect.rawValue,
      defaultModel: defaultModel,
      hasApiKey: hasAPIKey,
      workspace: workspace,
      cachedModelsJson: String(
        decoding: (try? JSONEncoder().encode(cachedModels)) ?? Data("[]".utf8), as: UTF8.self),
      createdAt: createdAt.recordMillis,
      sharedFrom: sharedFrom
    )
  }
}
