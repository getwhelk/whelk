import Foundation
import Testing

@testable import WhelkKit

@Suite("The answer's head")
struct UpstreamAnswerTests {
  private func response(_ headers: [String: String]) -> URLResponse {
    HTTPURLResponse(
      url: URL(string: "http://hub.local:41235/v1/chat/completions")!,
      statusCode: 200, httpVersion: nil, headerFields: headers)!
  }

  @Test("a cloud turn names the upstream that took it")
  func cloudTurn() {
    let answer = UpstreamAnswer(
      response: response(["X-Whelk-Exposure": "cloud", "X-Whelk-Upstream": "anthropic"]))
    #expect(answer == UpstreamAnswer(upstream: "anthropic", cloud: true))
  }

  @Test("a local turn is an answer too, so an earlier badge comes down")
  func localTurn() {
    let answer = UpstreamAnswer(response: response(["x-whelk-exposure": "local"]))
    #expect(answer == UpstreamAnswer(upstream: nil, cloud: false))
  }

  @Test("a bare model server sends no exposure, and the roster's word stands")
  func bareServer() {
    #expect(UpstreamAnswer(response: response(["Content-Type": "text/event-stream"])) == nil)
    #expect(UpstreamAnswer(response: URLResponse()) == nil)
  }
}
