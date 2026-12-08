import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("The OpenAI-compatible wire answers as the shared fixture says")
struct OpenAIChatFixtureTests {
  private let wire = RustChatWire()

  private func fixture() throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/openai-chat.json")
    return try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
  }

  private func cases(_ key: String) throws -> [[String: Any]] {
    try #require(try fixture()[key] as? [[String: Any]])
  }

  private func message(_ object: [String: Any]) -> ChatMessage {
    let attachments = (object["attachments"] as? [[String: Any]] ?? []).map {
      MessageAttachment(
        kind: MessageAttachment.Kind(rawValue: $0["kind"] as! String)!,
        mimeType: $0["mime_type"] as! String,
        data: Data(base64Encoded: $0["base64"] as! String)!)
    }
    return ChatMessage(
      role: Role(rawValue: object["role"] as! String)!, content: object["content"] as! String,
      attachments: attachments)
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

  private func url(_ value: Any?) -> URL { URL(string: value as! String)! }
  private func dialect(_ value: Any?) -> Dialect { Dialect(rawValue: value as! String)! }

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
        temperature: turn["temperature"] as? Double,
        maxTokens: turn["max_tokens"] as? Int,
        assistantMessageID: MessageID(rawValue: turn["assistant_message_id"] as! String))
      let built = wire.chatRequest(
        request, baseURL: url(turn["base_url"]), apiKey: turn["api_key"] as? String,
        dialect: dialect(turn["dialect"]), conversationID: turn["conversation_id"] as? String)
      #expect(json(built) == test["expected"] as! NSObject, "\(test["name"] ?? "")")
    }
    for test in try cases("models_requests") {
      let built = wire.modelsRequest(
        baseURL: url(test["base_url"]), apiKey: test["api_key"] as? String,
        dialect: dialect(test["dialect"]))
      #expect(json(built) == test["expected"] as! NSObject)
    }
    let resume = try #require(try fixture()["resume_request"] as? [String: Any])
    let built = wire.resumeRequest(
      path: resume["path"] as! String, baseURL: url(resume["base_url"]),
      apiKey: resume["api_key"] as? String, dialect: dialect(resume["dialect"]))
    #expect(json(built) == resume["expected"] as! NSObject)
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

  private func kind(_ wire: String) -> TransportKind {
    switch wire {
    case "timed_out": .timedOut
    case "connection_lost": .connectionLost
    case "cannot_connect": .cannotConnect
    case "unknown_host": .unknownHost
    case "offline": .offline
    case "transport_security": .transportSecurity
    default: .other
    }
  }

  private func failure(_ object: [String: Any]) -> (AdapterFailure, Int64?) {
    let (name, value) = object.first!
    let fields = value as! [String: Any]
    switch name {
    case "http":
      return (
        .http(
          status: fields["status"] as! Int, body: Data((fields["body"] as! String).utf8),
          retryAfter: fields["retry_after"] as? String),
        (fields["now_seconds"] as? NSNumber)?.int64Value
      )
    case "transport":
      return (.transport(kind(fields["kind"] as! String), detail: fields["detail"] as! String), nil)
    case "connectivity_timeout":
      return (.connectivityTimeout(seconds: fields["seconds"] as! Int), nil)
    case "invalid_base_url":
      return (.invalidBaseURL(fields["raw"] as! String), nil)
    default:
      return (.unclassified(fields["detail"] as! String), nil)
    }
  }

  @Test("every failure keeps the reason the fixture names")
  func failures() throws {
    let tests = try cases("failures")
    #expect(tests.count == 16)
    for test in tests {
      let (adapterFailure, now) = failure(test["failure"] as! [String: Any])
      var core = RustChatWire.core(adapterFailure)
      if case .http(let status, let body, let retryAfter, _) = core, let now {
        core = .http(status: status, body: body, retryAfter: retryAfter, nowSeconds: now)
      }
      let line = chatFailureErrorJson(
        failure: core, messageId: "a-1", attempts: UInt32(test["attempts"] as! Int))
      let error = try JSONDecoder().decode(SessionError.self, from: Data(line.utf8))
      var got = try #require(
        try JSONSerialization.jsonObject(with: JSONEncoder().encode(error)) as? [String: Any])
      got["message"] = nil
      var expected = try #require(test["expected"] as? [String: Any])
      expected["message_id"] = "a-1"
      #expect(got as NSDictionary == expected as NSDictionary, "\(test["failure"] ?? "")")
    }
    let transient = try #require(try fixture()["transient"] as? [String: Bool])
    for (name, expected) in transient {
      #expect(wire.isTransient(kind(name)) == expected, "\(name)")
    }
  }
}
