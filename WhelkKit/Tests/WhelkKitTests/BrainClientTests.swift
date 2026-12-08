import Foundation
import Testing

@testable import WhelkKit

@Suite("Org brain management transport")
struct BrainClientTests {
  private func session() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  private func baseURL(_ host: String) -> URL { URL(string: "http://\(host):41235")! }

  @Test("the episodes answer decodes the uuid, text and label")
  func listsEpisodes() async throws {
    let host = "brain-list.local"
    let payload = """
      {"episodes":[
       {"uuid":"3f2a9c1d","text":"The release train cuts on the 1st.","label":"open"},
       {"uuid":"0badc0de","text":"Payroll moves to Gusto in Q4.","label":"finance"}]}
      """
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/brain/episodes": [.http(status: 200, body: Data(payload.utf8))]
      ])
    let episodes = try await ConnectorSetupClient.brainEpisodes(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(episodes.count == 2)
    #expect(episodes[0].uuid == "3f2a9c1d")
    #expect(episodes[0].text == "The release train cuts on the 1st.")
    #expect(episodes[0].label == "open")
    #expect(episodes[1].uuid == "0badc0de")
  }

  @Test("a forget sends a DELETE to the episode route and reads the server message")
  func forgetsEpisode() async throws {
    let host = "brain-forget.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/brain/episodes/3f2a9c1d": [
          .http(status: 200, body: Data(#"{"message":"Forgot the memory for everyone."}"#.utf8))
        ]
      ])
    let message = try await ConnectorSetupClient.forgetBrainEpisode(
      uuid: "3f2a9c1d", baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(message == "Forgot the memory for everyone.")

    let recorded = try #require(StubURLProtocol.recordedRequests(host: host).first)
    #expect(recorded.path == "/admin/connectors/brain/episodes/3f2a9c1d")
  }

  @Test("a forget answer with no message decodes to an empty string")
  func forgetWithoutMessage() async throws {
    let host = "brain-forget-empty.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/admin/connectors/brain/episodes/x": [.http(status: 200, body: Data("{}".utf8))]
      ])
    let message = try await ConnectorSetupClient.forgetBrainEpisode(
      uuid: "x", baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(message.isEmpty)
  }
}
