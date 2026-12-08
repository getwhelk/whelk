import Foundation
import WhelkCore

public enum ImageDialect: String, Codable, Sendable, CaseIterable {
  case openAICompatible = "openai_compatible"
  case automatic1111 = "automatic1111"

  public var displayName: String {
    switch self {
    case .openAICompatible: "OpenAI-compatible"
    case .automatic1111: "Draw Things / AUTOMATIC1111"
    }
  }
}

public struct ImageGenerationRequest: Sendable, Equatable {
  public var prompt: String
  public var model: String?
  public var width: Int
  public var height: Int

  public init(prompt: String, model: String? = nil, width: Int = 1024, height: Int = 1024) {
    self.prompt = prompt
    self.model = model
    self.width = width
    self.height = height
  }
}

public enum ImageGenerationError: Error, Equatable {
  case notConfigured
  case invalidEndpoint(String)
  case http(status: Int)
  case noImage
  case transport(String)

  public var userMessage: String {
    switch self {
    case .notConfigured:
      return String(
        localized: "No image server is configured. Add one in Settings.",
        bundle: .module,
        comment: "Shown when image generation is used with no endpoint configured."
      )
    case .invalidEndpoint:
      return String(
        localized:
          "That image server address doesn't look like a URL. Try something like http://mac-studio.local:7860.",
        bundle: .module,
        comment: "Shown when the configured image server address can't be parsed."
      )
    case .http(let status):
      return String(
        localized: "The image server returned an error (HTTP \(status)). Check the server's logs.",
        bundle: .module,
        comment:
          "Shown when the image server answers with an error status. The placeholder is the status code."
      )
    case .noImage:
      return String(
        localized: "The image server answered but sent no image. Is a model loaded?",
        bundle: .module,
        comment:
          "Shown when the image server responds successfully but the response carries no image."
      )
    case .transport:
      return String(
        localized: "Can't reach your image server. Is it running, and is your VPN connected?",
        bundle: .module,
        comment: "Shown when the image server can't be reached at all."
      )
    }
  }
}

public struct ImageGenerationClient: Sendable {
  static let generationTimeout: TimeInterval = TimeInterval(imageGenerationSeconds())

  private let baseURL: URL
  private let dialect: ImageDialect
  private let apiKey: String?
  private let urlSession: WhelkURLSession

  public init(
    baseURL: URL, dialect: ImageDialect, apiKey: String? = nil, urlSession: URLSession? = nil
  ) {
    self.baseURL = baseURL
    self.dialect = dialect
    self.apiKey = apiKey
    self.urlSession = WhelkURLSession(urlSession ?? .shared)
  }

  public func urlRequest(for request: ImageGenerationRequest) -> URLRequest {
    let wire = imageRequest(
      baseUrl: baseURL.absoluteString, dialect: dialect.wire, apiKey: apiKey,
      ask: ImageAsk(
        prompt: request.prompt, model: request.model, width: UInt32(clamping: request.width),
        height: UInt32(clamping: request.height)))
    var urlRequest = URLRequest(url: URL(string: wire.url) ?? baseURL)
    urlRequest.httpMethod = wire.method
    urlRequest.timeoutInterval = Self.generationTimeout
    for header in wire.headers {
      urlRequest.setValue(header.value, forHTTPHeaderField: header.name)
    }
    urlRequest.httpBody = wire.body.map { Data($0.utf8) }
    return urlRequest
  }

  public func decodeImage(from data: Data) throws -> Data {
    guard
      let bytes = imageDecode(dialect: dialect.wire, body: String(decoding: data, as: UTF8.self))
    else { throw ImageGenerationError.noImage }
    return bytes
  }

  public static func mimeType(of bytes: Data) -> String {
    imageMimeType(bytes: bytes)
  }

  public func generate(_ request: ImageGenerationRequest) async throws -> Data {
    let (data, response): (Data, URLResponse)
    do {
      (data, response) = try await urlSession.data(for: urlRequest(for: request))
    } catch {
      throw ImageGenerationError.transport(error.localizedDescription)
    }
    if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
      throw ImageGenerationError.http(status: http.statusCode)
    }
    return try decodeImage(from: data)
  }
}

extension ImageDialect {
  var wire: ImageWireDialect {
    switch self {
    case .openAICompatible: .openaiCompatible
    case .automatic1111: .automatic1111
    }
  }
}
