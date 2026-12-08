import Foundation

public struct ServerHealth: Equatable, Sendable {
  public struct Disk: Equatable, Sendable {
    public let modelsBytes: Int64
    public let freeBytes: Int64
    public let budgetBytes: Int64?

    public var budgetRemainingBytes: Int64? {
      budgetBytes.map { max($0 - modelsBytes, 0) }
    }
  }

  public let version: String
  public let channel: String
  public let modelReady: Bool
  public let model: String?
  public let modelGap: String?
  public let disk: Disk?

  public static func parse(body: String) -> ServerHealth? {
    guard let wire = try? JSONDecoder().decode(Wire.self, from: Data(body.utf8)),
      wire.protocolVersion != nil
    else { return nil }
    return ServerHealth(
      version: wire.version ?? "",
      channel: wire.channel ?? "",
      modelReady: wire.modelReady ?? false,
      model: wire.model.flatMap { $0.isEmpty ? nil : $0 },
      modelGap: wire.modelGap.flatMap { $0.isEmpty ? nil : $0 },
      disk: wire.disk.map {
        Disk(
          modelsBytes: $0.modelsBytes ?? 0, freeBytes: $0.freeBytes ?? 0,
          budgetBytes: $0.budgetBytes)
      })
  }

  private struct Wire: Decodable {
    let version: String?
    let channel: String?
    let modelReady: Bool?
    let model: String?
    let modelGap: String?
    let disk: DiskWire?
    let protocolVersion: Int?

    enum CodingKeys: String, CodingKey {
      case version, channel, model, disk
      case modelReady = "model_ready"
      case modelGap = "model_gap"
      case protocolVersion = "protocol"
    }
  }

  private struct DiskWire: Decodable {
    let modelsBytes: Int64?
    let freeBytes: Int64?
    let budgetBytes: Int64?

    enum CodingKeys: String, CodingKey {
      case modelsBytes = "models_bytes"
      case freeBytes = "free_bytes"
      case budgetBytes = "budget_bytes"
    }
  }
}

public enum ServerHealthState: Equatable, Sendable {
  case up(ServerHealth)
  case reachableButUnreadable(AdapterError)
  case down(AdapterError)

  public var sentence: String? {
    switch self {
    case .up: nil
    case .reachableButUnreadable(let error), .down(let error): error.userMessage
    }
  }

  public var mayBeLocked: Bool {
    guard case .down(let error) = self else { return false }
    switch error {
    case .agentUnreachable, .network: return true
    default: return false
    }
  }
}

public struct ServerHealthClient: Sendable {
  public static func check(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async -> ServerHealthState {
    do {
      let body = try await send(
        "app", baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
      if let health = ServerHealth.parse(body: body) { return .up(health) }
      return .reachableButUnreadable(.serverAnswerUnreadable)
    } catch let appError {
      let error = adapterError(appError)
      guard
        (try? await send(
          "healthz", baseURL: baseURL, token: nil, urlSession: urlSession, timeout: timeout)) != nil
      else { return .down(error) }
      return .reachableButUnreadable(error)
    }
  }

  static func adapterError(_ error: Error) -> AdapterError {
    if let adapter = error as? AdapterError { return adapter }
    if let urlError = error as? URLError {
      return .network(urlError.code, description: urlError.localizedDescription)
    }
    return .serverAnswerUnreadable
  }

  static func send(
    _ path: String, baseURL: URL, token: String?, urlSession: URLSession?,
    timeout: TimeInterval
  ) async throws -> String {
    let call = HubCall(
      method: "GET", path: path, query: [], body: nil,
      timeoutSeconds: UInt32(timeout), eventStream: false)
    return try await ServerCall.send(
      call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
  }
}
