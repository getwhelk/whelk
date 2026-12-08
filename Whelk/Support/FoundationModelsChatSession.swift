import CoreGraphics
import Foundation
import ImageIO
import WhelkKit

#if canImport(FoundationModels)
  import FoundationModels
#endif

struct FoundationModelsChatSession: InferenceAdapter {
  var onTransportStatus: (@Sendable (TransportStatus) -> Void)?

  static let modelID = "apple-on-device"

  func models() async throws -> [ModelInfo] {
    [ModelInfo(id: Self.modelID, ownedBy: "apple")]
  }

  func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        await run(request, into: continuation)
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  private func run(
    _ request: ChatRequest, into continuation: AsyncStream<SessionEvent>.Continuation
  ) async {
    let messageID = request.assistantMessageID
    #if canImport(FoundationModels)
      if #available(iOS 26.0, macOS 26.0, *) {
        await respondOnDevice(request, messageID: messageID, into: continuation)
        return
      }
    #endif
    yieldUnavailable(messageID: messageID, into: continuation)
  }

  #if canImport(FoundationModels)
    @available(iOS 26.0, macOS 26.0, *)
    private func respondOnDevice(
      _ request: ChatRequest,
      messageID: MessageID,
      into continuation: AsyncStream<SessionEvent>.Continuation
    ) async {
      guard case .available = SystemLanguageModel.default.availability else {
        yieldUnavailable(messageID: messageID, into: continuation)
        return
      }
      let session = LanguageModelSession(
        instructions: request.systemPrompt ?? Self.defaultInstructions)
      do {
        try Task.checkCancellation()
        let text = Self.prompt(from: request.messages)
        let response: LanguageModelSession.Response<String>
        if #available(iOS 27.0, macOS 27.0, *) {
          let images = Self.cgImages(from: request.messages)
          if images.isEmpty {
            response = try await session.respond(to: text)
          } else {
            response = try await session.respond(options: GenerationOptions()) {
              text
              for image in images {
                Attachment(image)
              }
            }
          }
        } else {
          response = try await session.respond(to: text)
        }
        try Task.checkCancellation()
        continuation.yield(
          .messageStart(MessageStart(messageID: messageID, role: .assistant, model: Self.modelID)))
        onTransportStatus?(.streaming)
        if !response.content.isEmpty {
          continuation.yield(
            .messageDelta(MessageDelta(messageID: messageID, text: response.content)))
        }
        continuation.yield(.messageEnd(MessageEnd(messageID: messageID, stopReason: .natural)))
        continuation.yield(.done(Done()))
      } catch is CancellationError {
        continuation.yield(.done(Done()))
      } catch {
        continuation.yield(
          .error(
            .onDeviceInterrupted(
              underlying: String(describing: error), messageID: messageID
            )))
        continuation.yield(.done(Done()))
      }
    }
  #endif

  private func yieldUnavailable(
    messageID: MessageID, into continuation: AsyncStream<SessionEvent>.Continuation
  ) {
    continuation.yield(.error(.onDeviceUnavailable(messageID: messageID)))
    continuation.yield(.done(Done()))
  }

  static func prompt(from messages: [ChatMessage]) -> String {
    messages.map { message in
      switch message.role {
      case .user: "User: \(message.content)"
      case .assistant: "Assistant: \(message.content)"
      // lint-copy: not-user-facing
      case .tool: "Tool result: \(message.content)"
      case .system, .unknown: message.content
      }
    }.joined(separator: "\n\n")
  }

  /// The image attachments of the conversation, in order, decoded to CoreGraphics
  /// images for the on-device model. A byte string the decoder cannot read is
  /// dropped, so one bad image never fails the turn.
  static func cgImages(from messages: [ChatMessage]) -> [CGImage] {
    imageData(from: messages).compactMap(cgImage(from:))
  }

  static func imageData(from messages: [ChatMessage]) -> [Data] {
    messages.flatMap(\.attachments)
      .filter { $0.kind.isImagePart }
      .map(\.data)
  }

  static func cgImage(from data: Data) -> CGImage? {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
  }

  static let defaultInstructions =
    // lint-copy: not-user-facing
    "You are a helpful, concise assistant running privately on this device."
}

enum OnDeviceModel {
  static let displayName = String(
    localized: "On-device (Apple Intelligence)",
    comment: "The name of the model that the operating system supplies, in the setup flow.")
  static let sentinelURL = URL(string: "whelk://on-device")!

  static let inputTokenLimit: UInt32? = nil

  static var acceptsImages: Bool {
    if #available(iOS 27.0, macOS 27.0, *) {
      return true
    }
    return false
  }

  /// Whether the setup flow shows the on-device model, and whether a person can
  /// pick it. A recoverable state shows the row with its reason, so a model
  /// that still downloads is never a silent gap. An absent state hides it,
  /// because no action on this device makes it answer.
  enum Presence: Equatable {
    case ready
    case recoverable(String)
    case absent
  }

  static func classify(available: Bool, downloading: Bool, reason: String?) -> Presence {
    if available { return .ready }
    if downloading, let reason { return .recoverable(reason) }
    if let reason { return .recoverable(reason) }
    return .absent
  }

  /// The live presence. The platforms that cannot run the model at all, and the
  /// device that is not eligible, read as absent; a model that downloads, or an
  /// Apple Intelligence switch that is off, read as recoverable with the reason.
  static var presence: Presence {
    #if canImport(FoundationModels)
      if #available(iOS 26.0, macOS 26.0, *) {
        switch SystemLanguageModel.default.availability {
        case .available:
          return .ready
        case .unavailable(.deviceNotEligible):
          return .absent
        case .unavailable:
          return classify(available: false, downloading: isDownloading, reason: unavailableReason)
        }
      }
    #endif
    return .absent
  }

  static var isDownloading: Bool {
    #if canImport(FoundationModels)
      if #available(iOS 26.0, macOS 26.0, *) {
        if case .unavailable(.modelNotReady) = SystemLanguageModel.default.availability {
          return true
        }
      }
    #endif
    return false
  }

  static var isAvailable: Bool {
    #if canImport(FoundationModels)
      if #available(iOS 26.0, macOS 26.0, *) {
        if case .available = SystemLanguageModel.default.availability { return true }
      }
    #endif
    return false
  }

  static var unavailableReason: String? {
    #if canImport(FoundationModels)
      if #available(iOS 26.0, macOS 26.0, *) {
        switch SystemLanguageModel.default.availability {
        case .available:
          return nil
        case .unavailable(.deviceNotEligible):
          return String(
            localized: "This device cannot run the on-device model. Add a server to answer here.",
            comment: "Why the on-device model is offered but not usable."
          )
        case .unavailable(.appleIntelligenceNotEnabled):
          return String(
            localized:
              "Apple Intelligence is off. Turn it on in Settings to answer without a server.",
            comment: "Why the on-device model is offered but not usable."
          )
        case .unavailable(.modelNotReady):
          return String(
            localized:
              "Apple Intelligence is still downloading its model. This works once it finishes.",
            comment: "Why the on-device model is offered but not usable."
          )
        case .unavailable:
          return String(
            localized: "Apple Intelligence is not ready on this device.",
            comment: "Why the on-device model is offered but not usable."
          )
        }
      }
    #endif
    return String(
      localized: "The on-device model needs a newer version of the system.",
      comment: "Why the on-device model is offered but not usable."
    )
  }

  static func serverConfig() -> ServerConfig {
    ServerConfig(
      name: displayName,
      baseURL: sentinelURL,
      kind: .onDevice,
      defaultModel: FoundationModelsChatSession.modelID
    )
  }
}
