import Foundation
import Testing

@testable import WhelkKit

@Suite("Agent servers in the roster")
struct AgentServerRosterTests {

  private func makeStore() throws -> ServerStore {
    ServerStore(
      record: try WhelkRecord.inMemory(), secrets: InMemorySecretStore(),
      chatWire: StubChatWire(),
      anthropicWire: StubChatWire())
  }

  @Test("an agent backend round-trips with its workspace")
  func agentRoundTrips() throws {
    let store = try makeStore()
    let config = ServerConfig(
      name: "gpu-box",
      baseURL: URL(string: "http://gpu-box.local:4096")!,
      kind: .opencode,
      workspace: "~/whelk"
    )
    try store.save(config)

    let loaded = try #require(try store.server(id: config.id))
    #expect(loaded.kind == .opencode)
    #expect(loaded.workspace == "~/whelk")
  }

  @Test("the roster splits into chat and agent backends")
  func rosterSplits() throws {
    let store = try makeStore()
    try store.save(
      ServerConfig(
        name: "lm studio", baseURL: URL(string: "http://mac.local:1234")!, kind: .openAICompat))
    try store.save(
      ServerConfig(
        name: "opencode", baseURL: URL(string: "http://mac.local:4096")!, kind: .opencode))
    try store.save(
      ServerConfig(
        name: "hub", baseURL: URL(string: "http://mac.local:41235")!, kind: .whelkHub))
    try store.save(
      ServerConfig(
        name: "pi", baseURL: URL(string: "ssh://me@pi.local:22")!, kind: .pi))

    #expect(try store.chatServers().map(\.name).sorted() == ["hub", "lm studio"])
    #expect(try store.agentServers().count == 3)

    #expect(try !store.chatServers().contains { $0.kind == .opencode })
    #expect(try !store.chatServers().contains { $0.kind == .pi })
  }

  @Test("a chat send can't build an adapter for an agent backend")
  func agentHasNoChatAdapter() throws {
    let store = try makeStore()
    let config = ServerConfig(
      name: "opencode", baseURL: URL(string: "http://mac.local:4096")!, kind: .opencode)
    try store.save(config)

    #expect(throws: ServerStoreError.noNetworkAdapter(.opencode)) {
      _ = try store.adapter(for: config)
    }
  }

  @Test("a legacy settings URL is adopted as a roster row, once")
  func adoptsLegacySetting() throws {
    let store = try makeStore()

    let adopted = try #require(
      try store.adoptLegacyAgentServer(
        kind: .opencode,
        urlText: "http://gpu-box.local:4096",
        name: "OpenCode",
        defaultModel: "lm-studio/qwen3-coder"
      ))
    #expect(adopted.kind == .opencode)
    #expect(adopted.defaultModel == "lm-studio/qwen3-coder")

    let again = try store.adoptLegacyAgentServer(
      kind: .opencode, urlText: "http://gpu-box.local:4096", name: "OpenCode")
    #expect(again == nil)
    #expect(try store.agentServers().count == 1)
  }

  @Test("an empty or unparseable legacy setting adopts nothing")
  func ignoresEmptyLegacySetting() throws {
    let store = try makeStore()
    #expect(try store.adoptLegacyAgentServer(kind: .opencode, urlText: "", name: "x") == nil)
    #expect(try store.adoptLegacyAgentServer(kind: .opencode, urlText: "   ", name: "x") == nil)
    #expect(try store.adoptLegacyAgentServer(kind: .pi, urlText: "not a url", name: "x") == nil)
    #expect(try store.servers().isEmpty)
  }

  @Test("kinds classify themselves consistently")
  func kindClassification() {
    for kind in ServerKind.allCases {
      #expect(
        kind.isAgentBackend || kind.isChatBackend,
        "\(kind) would be unreachable from both the picker and the arm sheet")
      #expect(!kind.displayName.isEmpty)
    }
    #expect(ServerKind.opencode.isAgentBackend)
    #expect(ServerKind.pi.isAgentBackend)
    #expect(ServerKind.openAICompat.isChatBackend)
    #expect(ServerKind.onDevice.isChatBackend)
    #expect(ServerKind.anthropic.isChatBackend)

    #expect(ServerKind.whelkHub.isAgentBackend)
    #expect(ServerKind.whelkHub.isChatBackend)

    #expect(!ServerKind.opencode.isChatBackend)
    #expect(!ServerKind.pi.isChatBackend)

    #expect(ServerKind.acpDsh.isAgentBackend)
    #expect(!ServerKind.acpDsh.isChatBackend)
    #expect(!ServerKind.acpDsh.isCloud)
    #expect(ServerKind.acpDsh.isPairable)
    #expect(ServerKind.acpDsh.displayName == "DeepSeek Harness")
  }

  @Test("the dsh harness maps to and from its own kind")
  func dshHarnessRoundTrips() {
    #expect(AgentHarness(kind: .acpDsh) == .acpDsh)
    #expect(AgentHarness.acpDsh.serverKind == .acpDsh)
    #expect(AgentHarness.acpDsh.rawValue == "acp_dsh")
  }

  @Test("a chat send can't build an adapter for the dsh harness")
  func dshHasNoChatAdapter() throws {
    let store = try makeStore()
    let config = ServerConfig(
      name: "harness", baseURL: URL(string: "http://hub.local:41235")!, kind: .acpDsh)
    try store.save(config)
    #expect(throws: ServerStoreError.noNetworkAdapter(.acpDsh)) {
      _ = try store.adapter(for: config)
    }
  }

  @Test("a server row builds a chat adapter, so one address serves both roles")
  func hubBuildsChatAdapter() throws {
    let store = try makeStore()
    let config = ServerConfig(
      name: "hub", baseURL: URL(string: "http://hub.local:41235")!, kind: .whelkHub)
    try store.save(config, apiKey: "hub-bearer")

    let adapter = try store.adapter(for: config)
    #expect(adapter is OpenAICompatAdapter)

    #expect(try store.chatServers().contains { $0.id == config.id })
    #expect(try store.agentServers().contains { $0.id == config.id })
  }

  @Test("a server's chat adapter carries the bearer and the v1 prefix")
  func hubAdapterIsAddressedAtTheProxy() throws {
    let store = try makeStore()
    let config = ServerConfig(
      name: "hub", baseURL: URL(string: "http://hub.local:41235")!, kind: .whelkHub)
    try store.save(config, apiKey: "hub-bearer")

    let adapter = try #require(try store.adapter(for: config) as? OpenAICompatAdapter)

    #expect(adapter.apiKey == "hub-bearer")

    #expect(adapter.dialect == .generic)
    #expect(adapter.dialect.apiPathPrefix == "v1")
  }
}
