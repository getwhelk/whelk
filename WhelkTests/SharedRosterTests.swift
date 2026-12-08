import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Shared server roster")
struct SharedRosterTests {
  private func store() throws -> ServerStore {
    ServerStore(
      record: try WhelkRecord.inMemory(), secrets: InMemorySecrets(), chatWire: RustChatWire(),
      anthropicWire: RustAnthropicWire())
  }

  private final class InMemorySecrets: SecretStore, @unchecked Sendable {
    private var values: [String: String] = [:]
    private let lock = NSLock()
    func secret(for key: String) throws -> String? { lock.withLock { values[key] } }
    func setSecret(_ value: String?, for key: String) throws {
      lock.withLock { values[key] = value }
    }
  }

  @Test("a server added by hand belongs to nobody")
  func aPersonalServerHasNoTeam() throws {
    let store = try store()
    try store.save(ServerConfig(name: "Mine", baseURL: URL(string: "http://mac.local:1234")!))

    let saved = try #require(try store.servers().first)
    #expect(saved.sharedFrom == nil)
  }

  @Test("a shared server keeps its team through storage")
  func aSharedServerKeepsItsTeam() throws {
    let store = try store()
    try store.save(
      ServerConfig(
        name: "Studio",
        baseURL: URL(string: "http://mac.local:1234")!,
        sharedFrom: "Acme"
      ))

    let saved = try #require(try store.servers().first)
    #expect(saved.sharedFrom == "Acme")
  }

  @Test("re-saving a shared server keeps its team")
  func reSavingKeepsTheTeam() throws {
    let store = try store()
    var config = ServerConfig(
      name: "Studio",
      baseURL: URL(string: "http://mac.local:1234")!,
      sharedFrom: "Acme"
    )
    try store.save(config)
    config.name = "Studio (renamed)"
    try store.save(config)

    let saved = try #require(try store.servers().first)
    #expect(saved.name == "Studio (renamed)")
    #expect(saved.sharedFrom == "Acme", "the provenance was dropped by the upsert")
  }

  @Test("servers from two teams stay distinguishable")
  func twoTeamsStayApart() throws {
    let store = try store()
    try store.save(
      ServerConfig(
        name: "A", baseURL: URL(string: "http://a.local:1")!, sharedFrom: "Acme"
      ))
    try store.save(
      ServerConfig(
        name: "B", baseURL: URL(string: "http://b.local:1")!, sharedFrom: "Beta"
      ))
    try store.save(ServerConfig(name: "C", baseURL: URL(string: "http://c.local:1")!))

    let all = try store.servers()
    #expect(Set(all.compactMap(\.sharedFrom)) == ["Acme", "Beta"])
    #expect(all.filter { $0.sharedFrom == nil }.count == 1)
  }
}
