import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("The Anthropic wire answers as the shared fixture says")
struct AnthropicChatFixtureTests {
  private let wire = RustAnthropicWire()

  private func fixture() throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/anthropic-chat.json")
    return try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
  }

  private func cases(_ key: String) throws -> [[String: Any]] {
    try #require(try fixture()[key] as? [[String: Any]])
  }

  private func message(_ object: [String: Any]) -> ChatMessage {
    let images = (object["images"] as? [[String: Any]] ?? []).map {
      MessageAttachment(
        kind: .image, mimeType: $0["media_type"] as! String,
        data: Data(base64Encoded: $0["base64"] as! String)!)
    }
    return ChatMessage(
      role: Role(rawValue: object["role"] as! String)!, content: object["content"] as! String,
      attachments: images)
  }

  private func json(_ request: URLRequest?) -> NSObject {
    guard let request else { return NSNull() }
    var out: [String: Any] = [
      "url": request.url!.absoluteString,
      "method": request.httpMethod!,
      "headers": (request.allHTTPHeaderFields ?? [:]).filter {
        let key = $0.key.lowercased()
        return key != "x-whelk-timezone" && key != "x-whelk-tz-offset-min"
          && key != "x-whelk-units"
      },
    ]
    if let body = request.httpBody {
      out["body"] = try? JSONSerialization.jsonObject(with: body)
    }
    return out as NSDictionary
  }

  @Test("every request builds as the fixture says")
  func requests() throws {
    let chats = try cases("chat_requests")
    #expect(chats.count == 6)
    for test in chats {
      let turn = try #require(test["turn"] as? [String: Any])
      let request = ChatRequest(
        model: turn["model"] as! String,
        messages: (turn["messages"] as! [[String: Any]]).map(message),
        systemPrompt: turn["system_prompt"] as? String,
        maxTokens: turn["max_tokens"] as? Int)
      let built = wire.chatRequest(
        request, baseURL: URL(string: turn["base_url"] as! String)!,
        apiKey: turn["api_key"] as? String, promptCaching: turn["prompt_caching"] as! Bool)
      #expect(json(built) == test["expected"] as! NSObject, "\(test["name"] ?? "")")
    }
    for test in try cases("models_requests") {
      let built = wire.modelsRequest(
        baseURL: URL(string: test["base_url"] as! String)!, apiKey: test["api_key"] as? String)
      #expect(json(built) == test["expected"] as! NSObject)
    }
  }

  @Test("every model list reads as the fixture says")
  func modelLists() throws {
    for test in try cases("model_lists") {
      let listed = wire.models(from: Data((test["body"] as! String).utf8))
      let got: NSObject =
        listed.map { models in
          models.map {
            [
              "id": $0.id, "owned_by": $0.ownedBy ?? NSNull(),
              "exposure": $0.exposure?.rawValue ?? NSNull(),
            ] as NSDictionary
          } as NSArray
        } ?? NSNull()
      #expect(got == test["expected"] as! NSObject)
    }
  }

  private func failure(_ object: [String: Any]) -> ChatFailure {
    let (name, value) = object.first!
    let fields = value as! [String: Any]
    switch name {
    case "http":
      return .http(
        status: UInt16(fields["status"] as! Int), body: Data((fields["body"] as! String).utf8),
        retryAfter: fields["retry_after"] as? String,
        nowSeconds: (fields["now_seconds"] as? NSNumber)?.int64Value ?? 0)
    case "transport":
      let kind: TransportFailure =
        switch fields["kind"] as! String {
        case "timed_out": .timedOut
        case "cannot_connect": .cannotConnect
        default: .other
        }
      return .transport(kind: kind, detail: fields["detail"] as! String)
    case "connectivity_timeout":
      return .connectivityTimeout(seconds: UInt32(fields["seconds"] as! Int))
    case "invalid_base_url":
      return .invalidBaseUrl(raw: fields["raw"] as! String)
    default:
      return .unclassified(detail: fields["detail"] as! String)
    }
  }

  @Test("every failure keeps the reason the fixture names")
  func failures() throws {
    let tests = try cases("failures")
    #expect(tests.count == 9)
    for test in tests {
      let line = anthropicFailureErrorJson(
        failure: failure(test["failure"] as! [String: Any]), messageId: "a-1",
        attempts: UInt32(test["attempts"] as! Int))
      let error = RustChatWire.sessionError(line, messageID: MessageID("a-1"))
      var got = try #require(
        try JSONSerialization.jsonObject(with: JSONEncoder().encode(error)) as? [String: Any])
      got["message"] = nil
      var expected = try #require(test["expected"] as? [String: Any])
      expected["message_id"] = "a-1"
      #expect(got as NSDictionary == expected as NSDictionary, "\(test["failure"] ?? "")")
    }
  }

  @Test("every turn ends as the fixture says")
  func endings() throws {
    let tests = try cases("endings")
    #expect(tests.count == 5)
    for test in tests {
      let decoder = wire.decoder(assistantMessageID: MessageID("a-1"), requestedModel: "m")
      let events =
        decoder.push(Array((test["stream"] as! String).utf8)) + decoder.endOfStream()
      let error = events.lazy.compactMap { event -> String? in
        guard case .error(let error) = event else { return nil }
        return error.messageKey?.rawValue
      }.first
      let stop = events.lazy.compactMap { event -> String? in
        guard case .messageEnd(let end) = event else { return nil }
        return end.stopReason.rawValue
      }.first
      let name = test["name"] as! String
      #expect(
        (error.map { $0 as NSObject } ?? NSNull()) == test["expected_error"] as! NSObject, "\(name)"
      )
      #expect(
        (stop.map { $0 as NSObject } ?? NSNull()) == test["expected_stop"] as! NSObject, "\(name)")
      #expect(events.last.map { if case .done = $0 { true } else { false } } == true, "\(name)")
    }
  }
}
