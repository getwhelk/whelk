import Foundation

public struct AgentServerSecret: Sendable {
  public static let account = "app.whelk.agent-server"

  public struct Bound: Codable, Equatable, Sendable {
    public var host: String
    public var token: String
    public init(host: String, token: String) {
      self.host = host
      self.token = token
    }
  }

  private let secrets: any SecretStore

  public init(secrets: any SecretStore = KeychainSecretStore()) {
    self.secrets = secrets
  }

  public func load() throws -> Bound? {
    guard let raw = try secrets.secret(for: Self.account),
      let data = raw.data(using: .utf8),
      let bound = try? JSONDecoder().decode(Bound.self, from: data)
    else { return nil }
    return bound
  }

  public func store(_ token: String?, forHost host: String) throws {
    guard let token else {
      try clear()
      return
    }
    let data = try JSONEncoder().encode(Bound(host: host, token: token))
    try secrets.setSecret(String(decoding: data, as: UTF8.self), for: Self.account)
  }

  public func clear() throws {
    try secrets.setSecret(nil, for: Self.account)
  }
}
