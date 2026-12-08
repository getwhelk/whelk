import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite(.serialized)
struct SyncFoldTests {
  private let host = "sync-engine.local"
  private let syncKey = Data(repeating: 3, count: 32)

  private func temporaryPath() -> String {
    FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-sync-fold-\(UUID().uuidString).sqlite")
      .path
  }

  private func session() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [SyncStubProtocol.self]
    return URLSession(configuration: configuration)
  }

  private var baseURL: URL { URL(string: "http://\(host):41235")! }

  private func makeStores(_ secrets: InMemorySecretStore) throws -> (
    ConversationStore, PresetStore
  ) {
    let record = try WhelkRecord.open(
      path: temporaryPath(), secrets: secrets, deviceSecrets: secrets)
    return (
      ConversationStore(record: record, projector: RustProjector()),
      PresetStore(record: record)
    )
  }

  private func makeStore(_ secrets: InMemorySecretStore) throws -> ConversationStore {
    try makeStores(secrets).0
  }

  private func deviceID(_ secrets: InMemorySecretStore) throws -> String {
    let hex = try DeviceKey.loadOrCreate(in: secrets)
    let bytes = try #require(DeviceKey.bytes(hex))
    return try #require(devicePublicKey(secretKey: Data(bytes)))
  }

  @Test("a conversation written on one device folds onto another through the sync fold")
  func foldsAcrossDevices() async throws {
    SyncStubProtocol.reset()
    let defaultsA = UserDefaults(suiteName: "fold-a-\(UUID().uuidString)")!
    let defaultsB = UserDefaults(suiteName: "fold-b-\(UUID().uuidString)")!

    let secretsA = InMemorySecretStore()
    let a = try makeStore(secretsA)
    let deviceA = try deviceID(secretsA)
    let conversation = try a.createConversation()
    try a.append(
      .messageDelta(.init(messageID: .init("m"), channel: .text, text: "hello")),
      to: conversation.id)
    try a.append(
      .messageDelta(.init(messageID: .init("m"), channel: .text, text: " world")),
      to: conversation.id)

    try await SyncFold.syncAll(
      store: a, presets: PresetStore(record: try WhelkRecord.inMemory()), baseURL: baseURL,
      token: "tok", syncKey: syncKey, device: deviceA,
      defaults: defaultsA, urlSession: session())

    let secretsB = InMemorySecretStore()
    let b = try makeStore(secretsB)
    let deviceB = try deviceID(secretsB)
    try await SyncFold.syncAll(
      store: b, presets: PresetStore(record: try WhelkRecord.inMemory()), baseURL: baseURL,
      token: "tok", syncKey: syncKey, device: deviceB,
      defaults: defaultsB, urlSession: session())

    let rows = try b.events(for: conversation.id)
    #expect(rows.count == 2, "both events folded onto device b")
    #expect(rows.allSatisfy { $0.device == deviceA }, "they carry the author device")
    #expect(rows[0].event.typeTag == "message_delta")
    #expect(
      try b.sealReport(for: conversation.id).state == .intact,
      "the author device's chain verifies on the receiving device")

    try await SyncFold.syncAll(
      store: b, presets: PresetStore(record: try WhelkRecord.inMemory()), baseURL: baseURL,
      token: "tok", syncKey: syncKey, device: deviceB,
      defaults: defaultsB, urlSession: session())
    #expect(try b.events(for: conversation.id).count == 2, "a second sync is idempotent")
  }

  private func sync(
    _ store: ConversationStore, _ presets: PresetStore, _ device: String, _ defaults: UserDefaults
  ) async throws {
    try await SyncFold.syncAll(
      store: store, presets: presets, baseURL: baseURL, token: "tok", syncKey: syncKey,
      device: device, defaults: defaults, urlSession: session())
  }

  @Test("settings and presets follow the newest write across devices")
  func settingsAndPresetsFollowTheNewestWrite() async throws {
    SyncStubProtocol.reset()
    let defaultsA = UserDefaults(suiteName: "fields-a-\(UUID().uuidString)")!
    let defaultsB = UserDefaults(suiteName: "fields-b-\(UUID().uuidString)")!
    let secretsA = InMemorySecretStore()
    let secretsB = InMemorySecretStore()
    let (storeA, presetsA) = try makeStores(secretsA)
    let (storeB, presetsB) = try makeStores(secretsB)
    let deviceA = try deviceID(secretsA)
    let deviceB = try deviceID(secretsB)

    defaultsA.set("dark", forKey: SettingsKeys.appearance)
    defaultsA.set("server-a", forKey: SettingsKeys.lastUsedServerID)
    let reviewer = PresetRecord(
      name: "Reviewer", systemPrompt: "Be brief.", serverID: ServerID("local-server"),
      modelID: "qwen", connectorIDs: ["github"],
      createdAt: Date(timeIntervalSince1970: 1.7))
    try presetsA.save(reviewer)
    try await sync(storeA, presetsA, deviceA, defaultsA)
    try await sync(storeB, presetsB, deviceB, defaultsB)

    #expect(defaultsB.string(forKey: SettingsKeys.appearance) == "dark")
    #expect(defaultsB.string(forKey: SettingsKeys.lastUsedServerID) == nil)
    let arrived = try #require(try presetsB.preset(id: reviewer.id))
    #expect(arrived.name == "Reviewer")
    #expect(arrived.connectorIDs == ["github"])
    #expect(arrived.serverID == nil, "a server choice stays on its device")

    defaultsA.set("paper", forKey: SettingsKeys.appearance)
    FieldSync.note(
      conversations: storeA, presets: presetsA, defaults: defaultsA, device: deviceA,
      now: Date(timeIntervalSince1970: 100)
    )
    defaultsB.set("system", forKey: SettingsKeys.appearance)
    var renamed = arrived
    renamed.name = "Critic"
    try presetsB.save(renamed)
    FieldSync.note(
      conversations: storeB, presets: presetsB, defaults: defaultsB, device: deviceB,
      now: Date(timeIntervalSince1970: 200)
    )
    try await sync(storeA, presetsA, deviceA, defaultsA)
    try await sync(storeB, presetsB, deviceB, defaultsB)
    try await sync(storeA, presetsA, deviceA, defaultsA)

    #expect(defaultsA.string(forKey: SettingsKeys.appearance) == "system")
    #expect(defaultsB.string(forKey: SettingsKeys.appearance) == "system")
    #expect(try presetsA.preset(id: reviewer.id)?.name == "Critic")
    #expect(try presetsA.preset(id: reviewer.id)?.serverID == ServerID("local-server"))

    try presetsB.delete(id: reviewer.id)
    try await sync(storeB, presetsB, deviceB, defaultsB)
    try await sync(storeA, presetsA, deviceA, defaultsA)
    #expect(try presetsA.preset(id: reviewer.id) == nil, "a removal reaches every device")
  }
}
