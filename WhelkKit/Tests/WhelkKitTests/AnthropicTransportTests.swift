import Foundation
import Testing

@testable import WhelkKit

@Suite("Anthropic adapter transport")
struct AnthropicTransportTests {

  private static let successBody = Data(
    """
    event: message_start
    data: {"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-opus-4-8","usage":{"input_tokens":12,"output_tokens":1}}}

    event: content_block_start
    data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}

    event: content_block_delta
    data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}

    event: content_block_delta
    data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":", world."}}

    event: content_block_stop
    data: {"type":"content_block_stop","index":0}

    event: message_delta
    data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":8}}

    event: message_stop
    data: {"type":"message_stop"}

    """.utf8)

  private static let partialChunk = Data(
    """
    event: message_start
    data: {"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-opus-4-8","usage":{"input_tokens":12,"output_tokens":1}}}

    event: content_block_start
    data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}

    event: content_block_delta
    data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"partial"}}


    """.utf8)

  private let wire = StubChatWire()

  private func makeAdapter(host: String, responses: [StubURLProtocol.StubResponse])
    -> AnthropicCompatAdapter
  {
    StubURLProtocol.register(host: host, responses: responses)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    var adapter = AnthropicCompatAdapter(
      baseURL: URL(string: "http://\(host):443")!,
      apiKey: "sk-test",
      wire: wire,
      urlSession: URLSession(configuration: configuration)
    )
    adapter.retryDelays = [.zero, .zero]
    return adapter
  }

  private var chatRequest: ChatRequest {
    ChatRequest(model: "claude-opus-4-8", messages: [ChatMessage(role: .user, content: "hi")])
  }

  private func collect(_ adapter: AnthropicCompatAdapter, releasingDropFor host: String? = nil)
    async
  {
    for await _ in adapter.stream(chatRequest) {
      if let host { StubURLProtocol.releaseDrop(host: host) }
    }
  }

  private var ending: StubTurnDecoder.Ending? { wire.decoders.last?.ending }

  @Test("a transient connect failure is retried invisibly, and the answer ends cleanly")
  func retriesTransientConnectFailure() async {
    let adapter = makeAdapter(
      host: "anthropic-retry-recovers.local",
      responses: [
        .failure(.cannotConnectToHost),
        .failure(.networkConnectionLost),
        .http(status: 200, body: Self.successBody),
      ])

    await collect(adapter)

    #expect(StubURLProtocol.requestCount(host: "anthropic-retry-recovers.local") == 3)
    #expect(wire.decoders.map(\.ending) == [nil, nil, .endOfStream])
    #expect(wire.decoders.last?.received == Self.successBody)
  }

  @Test("HTTP errors are not retried, and the core gets the status and the body")
  func neverRetriesHTTPErrors() async {
    let body = Data(
      #"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#
        .utf8)
    let adapter = makeAdapter(
      host: "anthropic-retry-http.local", responses: [.http(status: 401, body: body)])

    await collect(adapter)

    #expect(StubURLProtocol.requestCount(host: "anthropic-retry-http.local") == 1)
    #expect(ending == .failed(.http(status: 401, body: body, retryAfter: nil), attempts: 1))
  }

  @Test("a mid-stream drop after visible text is not retried, and the core gets the drop")
  func midStreamDropPreservesPartial() async {
    let adapter = makeAdapter(
      host: "anthropic-midstream.local",
      responses: [
        .httpThenDrop(status: 200, partialBody: Self.partialChunk, failure: .networkConnectionLost)
      ])
    StubURLProtocol.gateDrop(host: "anthropic-midstream.local")

    await collect(adapter, releasingDropFor: "anthropic-midstream.local")

    #expect(!StubURLProtocol.dropGateExpired(host: "anthropic-midstream.local"))
    #expect(StubURLProtocol.requestCount(host: "anthropic-midstream.local") == 1)
    guard case .failed(.transport(.connectionLost, _), 1) = ending else {
      Issue.record("expected a dropped connection, got \(String(describing: ending))")
      return
    }
  }

  @Test("a plain HTTP address on a public host is refused before a byte leaves")
  func refusesCleartextToAPublicHost() async {
    let adapter = AnthropicCompatAdapter(
      baseURL: URL(string: "http://example.com:443")!, wire: wire)

    await collect(adapter)

    #expect(wire.decoders.count == 1)
    #expect(ending == .refused(.cleartextToPublicHost))
  }
}
