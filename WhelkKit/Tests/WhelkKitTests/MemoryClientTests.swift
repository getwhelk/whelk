import Foundation
import Testing

@testable import WhelkKit

@Suite("WhelkKit memory client")
struct MemoryClientTests {
  private func stubbedSession(host: String, responses: [StubURLProtocol.StubResponse]) -> URLSession
  {
    StubURLProtocol.register(host: host, responses: responses)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  @Test("memoryEntries decodes id, text, tags, parent and created time")
  func entriesDecode() async throws {
    let host = "memory-entries.local"
    let json = """
      {"entries":[
        {"id":7,"text":"dg prefers rebases","tags":["pref","git"],"parent_id":3,"created_at":1700000000},
        {"id":8,"text":"no tags here"}
      ]}
      """
    let session = stubbedSession(host: host, responses: [.http(status: 200, body: Data(json.utf8))])
    let entries = try await ConnectorSetupClient.memoryEntries(
      baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    #expect(entries.count == 2)
    #expect(
      entries[0]
        == MemoryEntry(
          id: 7, text: "dg prefers rebases", tags: ["pref", "git"], parentID: 3,
          createdAt: 1_700_000_000))
    #expect(
      entries[1] == MemoryEntry(id: 8, text: "no tags here", tags: [], parentID: nil, createdAt: 0),
      "a row with no tags, parent or time decodes to the empty and zero defaults")
  }

  @Test("forgetMemory returns every id the forget cascaded to")
  func forgetReturnsRemoved() async throws {
    let host = "memory-forget.local"
    let session = stubbedSession(
      host: host, responses: [.http(status: 200, body: Data(#"{"removed":[7,9,11]}"#.utf8))])
    let removed = try await ConnectorSetupClient.forgetMemory(
      id: 7, baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    #expect(removed == [7, 9, 11])
  }

  @Test("an unreadable body is a clear error, not a silent empty list")
  func unreadableThrows() async throws {
    let host = "memory-bad.local"
    let session = stubbedSession(
      host: host, responses: [.http(status: 200, body: Data("not json".utf8))])
    await #expect(throws: AdapterError.self) {
      _ = try await ConnectorSetupClient.memoryEntries(
        baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    }
  }
}
