import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite struct RustStreamDecoderTests {
  private func wire(_ chunks: [String]) -> [UInt8] {
    Array(chunks.map { "data: \($0)\n\n" }.joined().utf8)
  }

  private static let chatChunks = [
    #"{"model":"m","choices":[{"index":0,"delta":{"role":"assistant","content":"He"},"finish_reason":null}]}"#,
    #"{"model":"m","choices":[{"index":0,"delta":{"content":"llo"},"finish_reason":null}]}"#,
    #"{"model":"m","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
    #"{"model":"m","choices":[],"usage":{"prompt_tokens":5,"completion_tokens":2,"total_tokens":7}}"#,
    "[DONE]",
  ]

  private func run(batch: Int) -> (events: [SessionEvent], decoder: RustStreamDecoder) {
    let id = MessageID("asst-1")
    let decoder = RustStreamDecoder(
      ChatStreamDecoder(assistantMessageId: id.rawValue, requestedModel: "requested-model")
    )
    let bytes = wire(Self.chatChunks)
    var events: [SessionEvent] = []
    if batch == 0 {
      events += decoder.push(bytes)
    } else {
      for chunk in stride(from: 0, to: bytes.count, by: batch) {
        events += decoder.push(Array(bytes[chunk..<min(chunk + batch, bytes.count)]))
      }
    }
    events += decoder.finishInput()
    events += decoder.finishTurn(.completed)
    return (events, decoder)
  }

  private func text(_ events: [SessionEvent]) -> String {
    events.compactMap { event in
      if case .messageDelta(let delta) = event, delta.channel == .text { return delta.text }
      return nil
    }.joined()
  }

  @Test func rustDecoderStreamsARealChatTurn() {
    let (events, decoder) = run(batch: 1)
    #expect(decoder.decodedChunks == 4)
    #expect(decoder.sawDone)
    #expect(decoder.sawFinishReason)
    #expect(text(events) == "Hello")
    #expect(events.contains { if case .messageStart = $0 { return true } else { return false } })
    #expect(events.contains { if case .messageEnd = $0 { return true } else { return false } })
    #expect(events.contains { if case .done = $0 { return true } else { return false } })
    #expect(!events.contains { if case .error = $0 { return true } else { return false } })
  }

  @Test func decodeIsInvariantToByteChunking() {
    let whole = text(run(batch: 0).events)
    #expect(whole == "Hello")
    for batch in [1, 2, 3, 7, 32] {
      #expect(text(run(batch: batch).events) == whole, "batch \(batch) diverged")
    }
  }

  private static let textToolCalls = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/text-tool-calls")

  private func summary(_ bytes: [UInt8], step: Int) throws -> NSDictionary {
    let decoder = RustStreamDecoder(
      ChatStreamDecoder(assistantMessageId: "asst", requestedModel: "qwen3.8-27b-mlx"))
    var events: [SessionEvent] = []
    for at in stride(from: 0, to: bytes.count, by: step) {
      events += decoder.push(Array(bytes[at..<min(at + step, bytes.count)]))
    }
    events += decoder.finishInput()
    events += decoder.finishTurn(.completed)
    var text = ""
    var calls: [(id: String, name: String, arguments: String)] = []
    var stop: Any = NSNull()
    for event in events {
      switch event {
      case .messageDelta(let delta) where delta.channel == .text: text += delta.text
      case .toolCallStart(let start):
        calls.append((start.toolCallID.rawValue, start.name, ""))
      case .toolCallUpdate(let update):
        if let index = calls.firstIndex(where: { $0.id == update.toolCallID.rawValue }) {
          calls[index].arguments += update.argumentsFragment
        }
      case .messageEnd(let end): stop = end.stopReason.rawValue
      default: break
      }
    }
    let toolCalls: [[String: Any]] = try calls.map { call in
      [
        "name": call.name,
        "arguments": try JSONSerialization.jsonObject(with: Data(call.arguments.utf8)),
      ]
    }
    let answer: [String: Any] = ["text": text, "tool_calls": toolCalls, "stop_reason": stop]
    return NSDictionary(dictionary: answer)
  }

  @Test func textToolCallFixturesFoldToTheirGoldenAnswerAtAnyChunkSize() throws {
    let expected = try #require(
      try JSONSerialization.jsonObject(
        with: Data(contentsOf: Self.textToolCalls.appendingPathComponent("expected.json")))
        as? [String: NSDictionary])
    #expect(expected.count == 4)
    for (name, want) in expected {
      let bytes = try [UInt8](Data(contentsOf: Self.textToolCalls.appendingPathComponent(name)))
      for step in [bytes.count, 1, 7, 64] {
        #expect(try summary(bytes, step: step) == want, "\(name) at \(step) bytes")
      }
    }
  }

  @Test func anthropicDecoderIsWiredOverTheFFI() {
    let decoder = RustStreamDecoder(
      AnthropicStreamDecoder(assistantMessageId: "asst-2", requestedModel: "claude")
    )
    _ = decoder.push(Array("data: {\"type\":\"ping\"}\n\n".utf8))
    let terminal = decoder.finishTurn(.failed)
    #expect(terminal.contains { if case .done = $0 { return true } else { return false } })
  }
}
