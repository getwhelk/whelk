import Foundation
import WhelkCore

public struct SkillSummary: Sendable, Equatable, Identifiable {
  public let id: String
  public let name: String
  public let version: String
  public let description: String

  public init(id: String, name: String, version: String, description: String) {
    self.id = id
    self.name = name
    self.version = version
    self.description = description
  }
}

public enum SkillListClient {
  public static func list(
    baseURL: URL, token: String?, urlSession: URLSession? = nil, timeout: TimeInterval = 10
  ) async throws -> [SkillSummary] {
    let call = HubCall(
      method: "GET", path: "skills", query: [], body: nil, timeoutSeconds: UInt32(timeout),
      eventStream: false)
    let body = try await ServerCall.send(
      call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    return parse(body)
  }

  static func parse(_ body: String) -> [SkillSummary] {
    (WhelkCore.hubSkills(body: body) ?? []).map { skill in
      SkillSummary(
        id: skill.id, name: skill.name, version: skill.version, description: skill.description)
    }
  }
}
