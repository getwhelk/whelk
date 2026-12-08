import Foundation
import Testing

@testable import WhelkKit

@Suite("Tool review")
struct ToolReviewTests {
  private func fixture() throws -> Data {
    let url = try #require(
      Bundle.module.url(forResource: "tools", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared tools fixture"
    )
    return try Data(contentsOf: url)
  }

  @Test func theListingDecodesFromTheSharedFixture() throws {
    let review = try #require(hubToolReview(body: String(decoding: try fixture(), as: UTF8.self)))
    #expect(review.tools.map { $0.name } == ["home.get_states", "scr.read"])
    let api = review.tools[0]
    #expect(api.kind == ReviewedTool.openAPIKind && !api.enabled && api.reads == true)
    let brought = review.tools[1]
    #expect(brought.kind == ReviewedTool.mcpKind && brought.enabled && brought.reads == nil)
    #expect(brought.version == 2 && brought.description == "Read one task.")
    #expect(brought.versions[1].kind == "edit" && brought.versions[1].at == 1_760_000_000)
    #expect(
      brought.versions[1].diff.map { $0.op } == [ToolDiffLine.removed, ToolDiffLine.added])
    let source = try #require(review.sources.first)
    #expect(source.id == "home" && source.baseUrl == "http://10.0.0.2" && source.credential)
    #expect(source.skipped.count == 1 && !source.drafting)
  }

  @Test func anEditPostsTheTextWithTheOperatorBearerAndReplacesTheRow() async throws {
    let host = "d-tools-edit.local"
    let root = try JSONSerialization.jsonObject(with: try fixture()) as? [String: Any]
    let rows = try #require(root?["tools"] as? [[String: Any]])
    let row = try JSONSerialization.data(withJSONObject: rows[1])
    StubURLProtocol.register(
      host: host, pathResponses: ["/tools/scr.read/description": [.http(status: 200, body: row)]])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let updated = try await WhelkHubAdapter.describeTool(
      "scr.read", text: "Read one task.", baseURL: URL(string: "http://\(host):41235")!,
      token: "dev-token", urlSession: URLSession(configuration: config))
    #expect(updated.version == 2)
    let sent = try #require(StubURLProtocol.recordedRequests(host: host).first)
    let sentBody = try #require(sent.body)
    let body = try #require(try JSONSerialization.jsonObject(with: sentBody) as? [String: Any])
    #expect(body["text"] as? String == "Read one task.")
    #expect(
      StubURLProtocol.recordedHeaders(host: host).allSatisfy {
        $0.headers["Authorization"] == "Bearer dev-token"
      })
    let before = ToolReview(tools: [ReviewedTool(stub: "scr.read")], sources: [])
    #expect(before.replacing(updated).tools == [updated])
  }
}

extension ReviewedTool {
  fileprivate init(stub name: String) {
    self.init(
      name: name, source: "scr", kind: ReviewedTool.mcpKind, enabled: false, reads: nil,
      description: "", version: 1, versions: [])
  }
}
