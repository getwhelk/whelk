import Foundation
import Testing

@testable import WhelkKit

@Suite("Server store")
struct ServerStoreTests {

  private func makeStore() throws -> (ServerStore, InMemorySecretStore) {
    let secrets = InMemorySecretStore()
    return (
      ServerStore(
        record: try WhelkRecord.inMemory(), secrets: secrets, chatWire: StubChatWire(),
        anthropicWire: StubChatWire()), secrets
    )
  }

  private var sample: ServerConfig {
    ServerConfig(
      name: "Mac Studio",
      baseURL: URL(string: "http://mac-studio.local:1234")!,
      dialect: .lmStudio,
      defaultModel: "qwen/qwen3-30b-a3b-2507"
    )
  }

  @Test("save and fetch round-trips, including cached models")
  func roundTrip() throws {
    let (store, _) = try makeStore()
    var config = sample
    config.cachedModels = [ModelInfo(id: "m1", ownedBy: "org"), ModelInfo(id: "m2")]
    try store.save(config)

    let fetched = try #require(try store.server(id: config.id))
    #expect(fetched.name == "Mac Studio")
    #expect(fetched.baseURL.absoluteString == "http://mac-studio.local:1234")
    #expect(fetched.dialect == .lmStudio)
    #expect(fetched.defaultModel == "qwen/qwen3-30b-a3b-2507")
    #expect(fetched.cachedModels == config.cachedModels)
    #expect(!fetched.hasAPIKey)
  }

  @Test("adapters built by the store use the resilient streaming session")
  func adapterUsesStreamingSession() throws {
    let (store, _) = try makeStore()
    try store.save(sample)
    let adapter = try #require(try store.adapter(for: sample) as? OpenAICompatAdapter)
    #expect(adapter.urlSession.session === OpenAICompatAdapter.sharedStreamingSession)
    #expect(adapter.urlSession.session.configuration.timeoutIntervalForRequest == 300)
  }

  @Test("on-device kind round-trips and has no network adapter")
  func onDeviceKind() throws {
    let (store, _) = try makeStore()
    let config = ServerConfig(
      name: "On-device",
      baseURL: URL(string: "whelk://on-device")!,
      kind: .onDevice,
      defaultModel: "apple-on-device"
    )
    try store.save(config)

    let fetched = try #require(try store.server(id: config.id))
    #expect(fetched.kind == .onDevice)
    #expect(fetched.kind.isOnDevice)
    #expect(!fetched.kind.isCloud)

    #expect(throws: ServerStoreError.noNetworkAdapter(.onDevice)) {
      _ = try store.adapter(for: fetched)
    }
  }

  @Test("save is an upsert")
  func upsert() throws {
    let (store, _) = try makeStore()
    var config = sample
    try store.save(config)
    config.name = "Renamed"
    try store.save(config)
    #expect(try store.servers().count == 1)
    #expect(try store.server(id: config.id)?.name == "Renamed")
  }

  @Test("API keys live in the secret store, never the database")
  func apiKeyStorage() throws {
    let (store, secrets) = try makeStore()
    let config = sample
    try store.save(config, apiKey: "sk-local-secret")

    #expect(try store.apiKey(for: config.id) == "sk-local-secret")
    #expect(try store.server(id: config.id)?.hasAPIKey == true)
    #expect(try secrets.secret(for: config.id.rawValue) == "sk-local-secret")

    var renamed = try #require(try store.server(id: config.id))
    renamed.name = "still keyed"
    try store.save(renamed)
    #expect(try store.apiKey(for: config.id) == "sk-local-secret")

    try store.save(renamed, apiKey: .some(nil))
    #expect(try store.apiKey(for: config.id) == nil)
    #expect(try store.server(id: config.id)?.hasAPIKey == false)
  }

  @Test("deleting a server deletes its key")
  func deleteRemovesKey() throws {
    let (store, secrets) = try makeStore()
    let config = sample
    try store.save(config, apiKey: "sk-doomed")
    try store.delete(id: config.id)
    #expect(try store.servers().isEmpty)
    #expect(try secrets.secret(for: config.id.rawValue) == nil)
  }

  @Test("adapter(for:) carries the resolved key and dialect (openai-compat)")
  func adapterConstruction() throws {
    let (store, _) = try makeStore()
    let config = sample
    try store.save(config, apiKey: "sk-abc")
    let adapter = try #require(try store.adapter(for: config) as? OpenAICompatAdapter)
    #expect(adapter.baseURL == config.baseURL)
    #expect(adapter.apiKey == "sk-abc")
    #expect(adapter.dialect == .lmStudio)
  }

  @Test("a cloud server round-trips its kind and routes to the Anthropic adapter")
  func anthropicKindRoutes() throws {
    let (store, _) = try makeStore()
    var config = ServerConfig(
      name: "Claude",
      baseURL: URL(string: "https://api.anthropic.com")!,
      kind: .anthropic
    )
    try store.save(config, apiKey: "sk-ant-key")

    let loaded = try #require(try store.server(id: config.id))
    #expect(loaded.kind == .anthropic)

    let adapter = try #require(try store.adapter(for: config) as? AnthropicCompatAdapter)
    #expect(adapter.baseURL == config.baseURL)
    #expect(adapter.apiKey == "sk-ant-key")
    #expect((try store.adapter(for: config) as? OpenAICompatAdapter) == nil)

    config = ServerConfig(name: "Local", baseURL: URL(string: "http://localhost:1234")!)
    try store.save(config)
    #expect((try store.adapter(for: config)) is OpenAICompatAdapter)
  }
}
