import Foundation
import Testing

@testable import WhelkKit

@Suite("Approval rungs")
struct ApprovalRungTests {
  private func fixture() throws -> [String: Any] {
    let url = try #require(
      Bundle.module.url(
        forResource: "approval-rungs", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared approval-rungs fixture"
    )
    return try #require(
      try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
  }

  @Test func theLadderMatchesTheSharedFixture() throws {
    let root = try fixture()
    #expect(
      ApprovalRung.allCases.map { approvalRungWire(rung: $0) } == (root["rungs"] as? [String]))
    #expect(approvalRungWire(rung: .standard) == (root["default"] as? String))
    let unknown = try #require(root["unknown"] as? String)
    #expect(approvalRungFromWire(wire: unknown) == nil)
  }

  @Test func createSessionSendsThePickedRungAndOmitsItWhenNoneIsPicked() async throws {
    for (host, rung) in [
      ("d-rung-pick.local", ApprovalRung.networkOnly),
      ("d-rung-none.local", nil),
    ] {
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
        policy: rung, token: "dev-token", urlSession: URLSession(configuration: config)
      )
      let post = try #require(
        StubURLProtocol.recordedRequests(host: host).first { $0.path == "/session" })
      let body = try #require(post.body)
      let json = try #require(
        try JSONSerialization.jsonObject(with: body) as? [String: Any])
      #expect(json["policy"] as? String == rung.map { approvalRungWire(rung: $0) })
    }
  }
}
