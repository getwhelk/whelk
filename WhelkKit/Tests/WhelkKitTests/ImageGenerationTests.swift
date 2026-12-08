import Foundation
import Testing

@testable import WhelkKit

@Suite("Image generation")
struct ImageGenerationTests {

  private func client(_ dialect: ImageDialect, apiKey: String? = nil) -> ImageGenerationClient {
    ImageGenerationClient(
      baseURL: URL(string: "http://mac-studio.local:7860")!,
      dialect: dialect,
      apiKey: apiKey
    )
  }

  private func body(_ request: URLRequest) throws -> [String: Any] {
    let data = try #require(request.httpBody)
    return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
  }

  @Test("the OpenAI dialect posts to /v1/images/generations and asks for bytes")
  func openAIRequest() throws {
    let request = client(.openAICompatible)
      .urlRequest(
        for: ImageGenerationRequest(prompt: "a whelk", model: "flux", width: 512, height: 768))
    #expect(request.url?.path == "/v1/images/generations")
    #expect(request.httpMethod == "POST")

    let json = try body(request)
    #expect(json["prompt"] as? String == "a whelk")
    #expect(json["model"] as? String == "flux")
    #expect(json["size"] as? String == "512x768")
    #expect(json["response_format"] as? String == "b64_json")
  }

  @Test("the AUTOMATIC1111 dialect posts to /sdapi/v1/txt2img with its own field names")
  func automatic1111Request() throws {
    let request = client(.automatic1111)
      .urlRequest(for: ImageGenerationRequest(prompt: "a whelk", width: 512, height: 768))
    #expect(request.url?.path == "/sdapi/v1/txt2img")

    let json = try body(request)
    #expect(json["prompt"] as? String == "a whelk")
    #expect(json["width"] as? Int == 512)
    #expect(json["height"] as? Int == 768)
    #expect(json["size"] == nil)
  }

  @Test("an API key rides as a bearer header, and is absent when unset")
  func apiKeyHeader() {
    let withKey = client(.openAICompatible, apiKey: "sk-123")
      .urlRequest(for: ImageGenerationRequest(prompt: "x"))
    #expect(withKey.value(forHTTPHeaderField: "Authorization") == "Bearer sk-123")

    let without = client(.openAICompatible)
      .urlRequest(for: ImageGenerationRequest(prompt: "x"))
    #expect(without.value(forHTTPHeaderField: "Authorization") == nil)

    let empty = client(.openAICompatible, apiKey: "")
      .urlRequest(for: ImageGenerationRequest(prompt: "x"))
    #expect(empty.value(forHTTPHeaderField: "Authorization") == nil)
  }

  private let pixel =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="

  @Test("each dialect decodes its own response shape")
  func decodesBothShapes() throws {
    let openAI = Data(#"{"data":[{"b64_json":"\#(pixel)"}]}"#.utf8)
    #expect(try client(.openAICompatible).decodeImage(from: openAI).isEmpty == false)

    let a1111 = Data(#"{"images":["\#(pixel)"]}"#.utf8)
    #expect(try client(.automatic1111).decodeImage(from: a1111).isEmpty == false)

    #expect(throws: ImageGenerationError.noImage) {
      try client(.openAICompatible).decodeImage(from: a1111)
    }
    #expect(throws: ImageGenerationError.noImage) {
      try client(.automatic1111).decodeImage(from: openAI)
    }
  }

  @Test("a data-URL prefixed payload decodes")
  func stripsDataURLPrefix() throws {
    let prefixed = Data(#"{"images":["data:image/png;base64,\#(pixel)"]}"#.utf8)
    #expect(try client(.automatic1111).decodeImage(from: prefixed).isEmpty == false)
  }

  @Test("an empty or malformed response is an error, never empty bytes")
  func rejectsEmptyResponses() {
    for payload in [#"{}"#, #"{"data":[]}"#, #"{"images":[]}"#, "not json", #"{"images":[""]}"#] {
      #expect(throws: ImageGenerationError.noImage) {
        try client(.automatic1111).decodeImage(from: Data(payload.utf8))
      }
    }
  }

  @Test("the image type is sniffed from the bytes, not assumed")
  func sniffsMimeType() {
    #expect(
      ImageGenerationClient.mimeType(of: Data([0x89, 0x50, 0x4E, 0x47, 0x0D])) == "image/png")
    #expect(ImageGenerationClient.mimeType(of: Data([0xFF, 0xD8, 0xFF, 0xE0])) == "image/jpeg")
    #expect(ImageGenerationClient.mimeType(of: Data([0x47, 0x49, 0x46, 0x38])) == "image/gif")

    var webp = Data([0x52, 0x49, 0x46, 0x46, 0, 0, 0, 0])
    webp.append(contentsOf: [0x57, 0x45, 0x42, 0x50, 0])
    #expect(ImageGenerationClient.mimeType(of: webp) == "image/webp")

    #expect(ImageGenerationClient.mimeType(of: Data([0x00, 0x01])) == "image/png")

    var padded = Data(repeating: 0, count: 100)
    padded.append(webp)
    #expect(ImageGenerationClient.mimeType(of: padded.dropFirst(100)) == "image/webp")
  }

  @Test("error copy names the mechanism and the fix")
  func errorCopy() {
    #expect(ImageGenerationError.notConfigured.userMessage.contains("Settings"))
    #expect(ImageGenerationError.http(status: 503).userMessage.contains("503"))
    #expect(ImageGenerationError.noImage.userMessage.contains("model"))
  }
}
