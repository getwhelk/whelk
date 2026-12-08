import Foundation

public struct PulledModel: Equatable, Sendable, Identifiable {
  public let repo: String
  public let commit: String
  public let license: String?
  public let totalBytes: Int64
  public let verified: Bool

  public var id: String { repo }
  public var shortCommit: String { String(commit.prefix(12)) }
}

public struct ModelPull: Equatable, Sendable, Identifiable {
  public enum State: String, Sendable {
    case running, done, failed
  }

  public let repo: String
  public let revision: String
  public let state: State
  public let bytesDone: Int64
  public let bytesTotal: Int64
  public let error: String?

  public var id: String { "\(repo)@\(revision)" }

  public var fraction: Double {
    guard bytesTotal > 0 else { return 0 }
    return min(Double(bytesDone) / Double(bytesTotal), 1)
  }
}

public struct ModelStoreReport: Equatable, Sendable {
  public let models: [PulledModel]
  public let pulls: [ModelPull]
  public let hostModel: String?
  public let hostState: String?

  public func isActive(_ model: PulledModel) -> Bool {
    guard let hostModel else { return false }
    return hostModel == model.repo || hostModel.hasPrefix("\(model.repo):")
  }

  public static func parse(body: String) -> ModelStoreReport? {
    guard let wire = try? JSONDecoder().decode(Wire.self, from: Data(body.utf8)) else {
      return nil
    }
    return ModelStoreReport(
      models: (wire.models ?? []).map { manifest in
        PulledModel(
          repo: manifest.repo, commit: manifest.commit ?? "", license: manifest.license,
          totalBytes: manifest.files.reduce(0) { $0 + ($1.size ?? 0) },
          verified: !manifest.files.isEmpty && manifest.files.allSatisfy { $0.sha256 != nil })
      },
      pulls: (wire.pulls ?? []).map { pull in
        ModelPull(
          repo: pull.repo, revision: pull.revision ?? "main",
          state: ModelPull.State(rawValue: pull.state ?? "") ?? .running,
          bytesDone: pull.bytesDone ?? 0, bytesTotal: pull.bytesTotal ?? 0, error: pull.error)
      },
      hostModel: wire.host?.model.flatMap { $0.isEmpty ? nil : $0 },
      hostState: wire.host?.state)
  }

  private struct Wire: Decodable {
    struct File: Decodable {
      let size: Int64?
      let sha256: String?
    }
    struct Manifest: Decodable {
      let repo: String
      let commit: String?
      let license: String?
      let files: [File]
    }
    struct Pull: Decodable {
      let repo: String
      let revision: String?
      let state: String?
      let bytesDone: Int64?
      let bytesTotal: Int64?
      let error: String?

      enum CodingKeys: String, CodingKey {
        case repo, revision, state, error
        case bytesDone = "bytes_done"
        case bytesTotal = "bytes_total"
      }
    }
    struct Host: Decodable {
      let state: String?
      let model: String?
    }
    let models: [Manifest]?
    let pulls: [Pull]?
    let host: Host?
  }
}

public struct ServerUpdateStatus: Equatable, Sendable {
  public let latest: String
  public let available: Bool
  public let autoUpdate: Bool

  public static func parse(body: String) -> ServerUpdateStatus? {
    guard let wire = try? JSONDecoder().decode(Wire.self, from: Data(body.utf8)),
      let available = wire.available
    else {
      return nil
    }
    return ServerUpdateStatus(
      latest: wire.latest ?? "", available: available, autoUpdate: wire.autoUpdate ?? false)
  }

  private struct Wire: Decodable {
    let latest: String?
    let available: Bool?
    let autoUpdate: Bool?

    enum CodingKeys: String, CodingKey {
      case latest, available
      case autoUpdate = "auto_update"
    }
  }
}

public struct ServerModelsClient: Sendable {
  public static func operatorUpdate(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> ServerUpdateStatus? {
    do {
      let body = try await send(
        "GET", "admin/update", body: nil, baseURL: baseURL, token: token, urlSession: urlSession,
        timeout: timeout)
      return ServerUpdateStatus.parse(body: body)
    } catch AdapterError.http(let status, _) where Self.notOperatorStatuses.contains(status) {
      return nil
    }
  }

  public static func operatorReport(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> ModelStoreReport? {
    do {
      return try await report(
        baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    } catch AdapterError.http(let status, _) where Self.notOperatorStatuses.contains(status) {
      return nil
    }
  }

  public static func report(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> ModelStoreReport {
    let body = try await send(
      "GET", "admin/models", body: nil, baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
    guard let report = ModelStoreReport.parse(body: body) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return report
  }

  public static func pull(
    repo: String, quant: String?, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await send(
      "POST", "admin/models/pull", body: pullBody(repo: repo, quant: quant), baseURL: baseURL,
      token: token, urlSession: urlSession, timeout: timeout)
  }

  public static func remove(
    repo: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await send(
      "DELETE", removePath(repo: repo), body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  public static func setActiveModel(
    repo: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    try await write(
      ["WHELK_MODEL_HOST_MODEL": repo], baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
  }

  public static func setDiskBudget(
    gigabytes: Int?, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    try await write(
      ["WHELK_MODEL_DISK_BUDGET_GB": gigabytes.map(String.init) ?? ""], baseURL: baseURL,
      token: token, urlSession: urlSession, timeout: timeout)
  }

  static let notOperatorStatuses: Set<Int> = [401, 403, 404]

  static func pullBody(repo: String, quant: String?) -> String {
    var object: [String: String] = ["repo": repo]
    if let quant, !quant.isEmpty { object["quant"] = quant }
    return jsonString(object)
  }

  static func removePath(repo: String) -> String {
    "admin/models/\(repo)"
  }

  private static func write(
    _ settings: [String: String], baseURL: URL, token: String?, urlSession: URLSession?,
    timeout: TimeInterval
  ) async throws {
    _ = try await send(
      "POST", "admin/settings", body: jsonString(settings), baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  static func jsonString(_ object: [String: String]) -> String {
    let data =
      (try? JSONSerialization.data(
        withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes])) ?? Data()
    return String(decoding: data, as: UTF8.self)
  }

  static func send(
    _ method: String, _ path: String, body: String?, baseURL: URL, token: String?,
    urlSession: URLSession?, timeout: TimeInterval
  ) async throws -> String {
    let call = HubCall(
      method: method, path: path, query: [], body: body, timeoutSeconds: UInt32(timeout),
      eventStream: false)
    do {
      return try await ServerCall.send(
        call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    } catch {
      throw ServerHealthClient.adapterError(error)
    }
  }
}
