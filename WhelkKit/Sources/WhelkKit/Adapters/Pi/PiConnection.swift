import Foundation

public struct PiConnection: Sendable, Equatable {
  public static let defaultPort = 22

  public var username: String
  public var host: String
  public var port: Int

  public init(username: String, host: String, port: Int = PiConnection.defaultPort) {
    self.username = username
    self.host = host
    self.port = port
  }

  public init?(urlString: String) {
    guard let url = URL(string: urlString) else { return nil }
    self.init(url)
  }

  public init?(_ url: URL) {
    guard url.scheme?.lowercased() == "ssh",
      let user = url.user, !user.isEmpty,
      let host = url.host, !host.isEmpty
    else { return nil }
    self.init(username: user, host: host, port: url.port ?? PiConnection.defaultPort)
  }

  public var url: URL {
    var components = URLComponents()
    components.scheme = "ssh"
    components.user = username
    components.host = host
    components.port = port
    return components.url ?? URL(string: "ssh://\(username)@\(host):\(port)")!
  }

  public var urlString: String { url.absoluteString }

  public var keychainTag: String { "\(username)@\(host):\(port)" }
}
