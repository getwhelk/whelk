import Foundation

public struct DiscoveredEndpoint: Sendable, Equatable {
  public var name: String
  public var url: URL
  public var suggestedDialect: Dialect
  public var isWhelkServer: Bool

  public init(name: String, url: URL, suggestedDialect: Dialect, isWhelkServer: Bool = false) {
    self.name = name
    self.url = url
    self.suggestedDialect = suggestedDialect
    self.isWhelkServer = isWhelkServer
  }
}

extension Array where Element == DiscoveredEndpoint {
  public func whelkServerFirst() -> [DiscoveredEndpoint] {
    sorted { a, b in
      if a.isWhelkServer != b.isWhelkServer { return a.isWhelkServer }
      return a.suggestedDialect.rawValue < b.suggestedDialect.rawValue
    }
  }
}
