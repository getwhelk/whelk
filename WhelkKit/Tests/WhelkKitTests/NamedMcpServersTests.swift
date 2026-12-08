import Foundation
import Testing

@testable import WhelkKit

@Suite("Named MCP servers")
struct NamedMcpServersTests {
  private func fixture() throws -> [String: Any] {
    let url = try #require(
      Bundle.module.url(
        forResource: "mcp-servers", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared mcp-servers fixture"
    )
    return try #require(
      try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
  }

  @Test func theListingAndThePickedNamesMatchTheSharedFixture() throws {
    let root = try fixture()
    let listing = try JSONSerialization.data(withJSONObject: try #require(root["listing"]))
    let parsed = try WhelkHubAdapter.namedMcpServers(from: listing)
    let rows = try #require(root["parsed"] as? [[String: Any]])
    #expect(
      parsed
        == rows.map {
          WhelkHubAdapter.NamedMcpServer(
            name: $0["name"] as? String ?? "",
            healthy: $0["healthy"] as? Bool ?? false,
            problem: $0["problem"] as? String
          )
        })
    let picked = Set(try #require(root["picked"] as? [String]))
    #expect(
      WhelkHubAdapter.pickedMcpServers(parsed, picked: picked)
        == (root["mcp_servers"] as? [String]))
  }

  @Test func theListIsReadWithTheServersBearer() async throws {
    let host = "d-mcp-list.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/mcp/servers": [
          .http(
            status: 200,
            body: Data(#"{"servers":[{"name":"scriptorium","healthy":true}]}"#.utf8))
        ]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let servers = try await WhelkHubAdapter.mcpServers(
      baseURL: URL(string: "http://\(host):41235")!, token: "dev-token",
      urlSession: URLSession(configuration: config))
    #expect(servers == [.init(name: "scriptorium", healthy: true, problem: nil)])
    let headers = StubURLProtocol.recordedHeaders(host: host)
    #expect(headers.allSatisfy { $0.headers["Authorization"] == "Bearer dev-token" })
  }

  @Test func createSessionSendsThePickedNamesAndOmitsTheKeyWhenNoneIsPicked() async throws {
    for (host, picked) in [("d-mcp-pick.local", ["scriptorium"]), ("d-mcp-none.local", [])] {
      StubURLProtocol.register(
        host: host,
        pathResponses: [
          "/session": [.http(status: 200, body: Data(#"{"session_id":"ses_new"}"#.utf8))],
          "/app": [
            .http(
              status: 200,
              body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":1}"#.utf8))
          ],
        ])
      let config = URLSessionConfiguration.ephemeral
      config.protocolClasses = [StubURLProtocol.self]
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://\(host):41235")!,
        workspace: "~/whelk", modelEndpoint: "", model: "qwen3",
        mcpServers: picked, token: "dev-token", urlSession: URLSession(configuration: config)
      )
      let post = try #require(
        StubURLProtocol.recordedRequests(host: host).first { $0.path == "/session" })
      let body = try #require(post.body)
      let json = try #require(
        try JSONSerialization.jsonObject(with: body) as? [String: Any])
      #expect(json["mcp_servers"] as? [String] == (picked.isEmpty ? nil : picked))
    }
  }
}
