import Foundation
import Testing

@testable import WhelkKit

@Suite("Writing-style profile management transport")
struct StyleProfileClientTests {
  private func session() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  private func baseURL(_ host: String) -> URL { URL(string: "http://\(host):41235")! }

  @Test("the profile answer decodes the fields")
  func readsProfile() async throws {
    let host = "style-read.local"
    let payload = """
      {"enabled":true,"profile":"Warm and brief. Opens with Hi, signs off Dunc.",
       "built_at":"2026-11-04T00:00:00Z","sample_size":40,"edited":false}
      """
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/style-profile": [.http(status: 200, body: Data(payload.utf8))]
      ])
    let view = try await ConnectorSetupClient.styleProfile(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(view.enabled)
    #expect(view.profile == "Warm and brief. Opens with Hi, signs off Dunc.")
    #expect(view.sampleSize == 40)
    #expect(view.edited == false)
  }

  @Test("an off server with no profile decodes to disabled and nil")
  func readsOffServer() async throws {
    let host = "style-off.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/style-profile": [
          .http(status: 200, body: Data(#"{"enabled":false}"#.utf8))
        ]
      ])
    let view = try await ConnectorSetupClient.styleProfile(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(view.enabled == false)
    #expect(view.profile == nil)
    #expect(view.sampleSize == 0)
  }

  @Test("an edit posts the profile to the style route")
  func writesProfile() async throws {
    let host = "style-write.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/style-profile": [.http(status: 200, body: Data("{}".utf8))]
      ])
    try await ConnectorSetupClient.writeStyleProfile(
      profile: "Edited guidance.", baseURL: baseURL(host), token: "tok", urlSession: session())
    let recorded = try #require(StubURLProtocol.recordedRequests(host: host).first)
    #expect(recorded.path == "/admin/connectors/style-profile")
    let body = try #require(recorded.body)
    #expect(String(decoding: body, as: UTF8.self).contains("Edited guidance."))
  }

  @Test("a rebuild posts to the rebuild route and reads the sample count")
  func rebuildsProfile() async throws {
    let host = "style-rebuild.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/style-profile/rebuild": [
          .http(status: 200, body: Data(#"{"built":40}"#.utf8))
        ]
      ])
    let count = try await ConnectorSetupClient.rebuildStyleProfile(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(count == 40)
    let recorded = try #require(StubURLProtocol.recordedRequests(host: host).first)
    #expect(recorded.path == "/admin/connectors/style-profile/rebuild")
  }

  @Test("a delete sends a DELETE to the style route")
  func deletesProfile() async throws {
    let host = "style-delete.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/style-profile": [
          .http(status: 200, body: Data(#"{"deleted":true}"#.utf8))
        ]
      ])
    try await ConnectorSetupClient.deleteStyleProfile(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    let recorded = try #require(StubURLProtocol.recordedRequests(host: host).first)
    #expect(recorded.path == "/admin/connectors/style-profile")
  }
}
