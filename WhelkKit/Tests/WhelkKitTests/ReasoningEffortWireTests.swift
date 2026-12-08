import Foundation
import Testing
import WhelkCore

@testable import WhelkKit

@Suite("The composer reasoning effort reaches the wire")
struct ReasoningEffortWireTests {
  private func body(for request: ChatRequest) throws -> [String: Any] {
    let url = try #require(URL(string: "http://127.0.0.1:1234"))
    let built = try #require(
      RustChatWire().chatRequest(
        request, baseURL: url, apiKey: nil, dialect: .lmStudio, conversationID: nil))
    let data = try #require(built.httpBody)
    return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
  }

  @Test("a chosen effort becomes reasoning_effort in the OpenAI body")
  func effortReachesBody() throws {
    let request = ChatRequest(
      model: "gpt-oss", messages: [ChatMessage(role: .user, content: "hi")],
      reasoningEffort: .high)
    #expect(try body(for: request)["reasoning_effort"] as? String == "high")
  }

  @Test("no effort leaves the field out of the OpenAI body")
  func noEffortOmitsField() throws {
    let request = ChatRequest(
      model: "gpt-oss", messages: [ChatMessage(role: .user, content: "hi")])
    #expect(try body(for: request)["reasoning_effort"] == nil)
  }

  @Test("a cached model from before the flag decodes as not a reasoning model")
  func modelInfoDefaultsReasoningToFalse() throws {
    let legacy = Data(#"{"id":"gpt-oss","ownedBy":"local"}"#.utf8)
    let model = try JSONDecoder().decode(ModelInfo.self, from: legacy)
    #expect(model.reasoning == false)
  }
}
