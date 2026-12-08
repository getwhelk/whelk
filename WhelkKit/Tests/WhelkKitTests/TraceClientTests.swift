import Foundation
import Testing

@testable import WhelkKit

@Suite("WhelkKit trace client")
struct TraceClientTests {
  private func stubbedSession(host: String, responses: [StubURLProtocol.StubResponse]) -> URLSession
  {
    StubURLProtocol.register(host: host, responses: responses)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  @Test("trace decodes its turns and tool calls")
  func traceDecode() async throws {
    let host = "trace-ok.local"
    let json = """
      {"session_id":"ses_7","turns":[
        {"message_id":"m1","started_at_ms":1700000000000,"ended_at_ms":1700000002000,
         "model":"qwen3","server":"lmstudio","stop_reason":"end_turn",
         "tokens":{"prompt_tokens":120,"completion_tokens":40,"total_tokens":160},
         "tool_calls":[
           {"tool_call_id":"c1","name":"grep","duration_ms":12,"status":"ok","rung":"free",
            "approval_requested":false},
           {"tool_call_id":"c2","name":"fetch","connector":"web_fetch","status":"error",
            "rung":"every_action","approval_requested":true}
         ],
         "errors":[],"reverts":["undid edit to main.rs"]}
      ]}
      """
    let session = stubbedSession(host: host, responses: [.http(status: 200, body: Data(json.utf8))])
    let trace = try await TraceClient.trace(
      id: "ses_7", baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    #expect(trace.sessionId == "ses_7")
    #expect(trace.turns.count == 1)
    let turn = trace.turns[0]
    #expect(turn.model == "qwen3")
    #expect(turn.stopReason == "end_turn")
    #expect(turn.tokens?.totalTokens == 160)
    #expect(turn.toolCalls.count == 2)
    #expect(turn.toolCalls[0].rung == "free")
    #expect(turn.toolCalls[0].status == "ok")
    #expect(turn.toolCalls[0].approvalRequested == false)
    #expect(turn.toolCalls[1].connector == "web_fetch")
    #expect(turn.toolCalls[1].status == "error")
    #expect(turn.toolCalls[1].approvalRequested == true)
    #expect(turn.reverts == ["undid edit to main.rs"])
  }

  @Test("trace tolerates a turn with the minimum fields")
  func traceMinimalTurn() async throws {
    let host = "trace-min.local"
    let json = """
      {"session_id":"ses_8","turns":[{"message_id":"m1","started_at_ms":1700000000000}]}
      """
    let session = stubbedSession(host: host, responses: [.http(status: 200, body: Data(json.utf8))])
    let trace = try await TraceClient.trace(
      id: "ses_8", baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    let turn = trace.turns[0]
    #expect(turn.model == nil)
    #expect(turn.tokens == nil)
    #expect(turn.toolCalls.isEmpty)
    #expect(turn.errors.isEmpty)
    #expect(turn.reverts.isEmpty)
  }

  @Test("trace surfaces an unreadable answer as an error")
  func traceUnreadable() async throws {
    let host = "trace-bad.local"
    let session = stubbedSession(
      host: host, responses: [.http(status: 200, body: Data("not json".utf8))])
    await #expect(throws: AdapterError.self) {
      _ = try await TraceClient.trace(
        id: "ses_9", baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    }
  }
}
