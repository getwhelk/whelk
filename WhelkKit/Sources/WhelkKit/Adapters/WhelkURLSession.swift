import Foundation

public struct WhelkURLSession: Sendable {
  let session: URLSession

  public init(_ session: URLSession) {
    self.session = session
  }

  public func data(
    for request: URLRequest,
    delegate: (any URLSessionTaskDelegate)? = nil
  ) async throws -> (Data, URLResponse) {
    try Self.refuseUnsafeTransport(request)
    return try await session.data(for: request, delegate: delegate)
  }

  public func bytes(
    for request: URLRequest,
    delegate: (any URLSessionTaskDelegate)? = nil
  ) async throws -> (URLSession.AsyncBytes, URLResponse) {
    try Self.refuseUnsafeTransport(request)
    return try await session.bytes(for: request, delegate: delegate)
  }

  static func refuseUnsafeTransport(_ request: URLRequest) throws {
    guard let url = request.url else {
      throw AdapterError.invalidBaseURL("")
    }
    switch ServerExposure(url: url) {
    case .exposed: throw AdapterError.cleartextToPublicHost
    case .ambiguousHost: throw AdapterError.ambiguousHostLiteral
    case .loopback, .privateNetwork, .encrypted, .tunneled: return
    }
  }
}
