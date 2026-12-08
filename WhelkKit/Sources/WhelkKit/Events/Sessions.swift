import Foundation

public protocol ChatSession: Sendable {
  func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent>
}

public protocol InferenceAdapter: ChatSession {
  var onTransportStatus: (@Sendable (TransportStatus) -> Void)? { get set }
  func models() async throws -> [ModelInfo]
}

public protocol AgentSession: ChatSession {
  func respond(
    to request: PermissionRequestID,
    selecting option: PermissionOptionID
  ) async throws
}
