import Foundation

extension URL {
  public init?(userEntered text: String) {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return nil }
    let withScheme = trimmed.contains("://") ? trimmed : "http://\(trimmed)"
    guard let url = URL(string: withScheme),
      url.host() != nil,
      let scheme = url.scheme, !scheme.isEmpty
    else { return nil }
    self = url
  }

  public func namesSameEndpoint(as other: URL) -> Bool {
    func routingParts(_ url: URL) -> String {
      let scheme = (url.scheme ?? "").lowercased()
      let host = url.host()?.lowercased() ?? ""
      let port = url.port.map(String.init) ?? ""
      var path = url.path()
      while path.hasSuffix("/") { path.removeLast() }
      return "\(scheme)://\(host):\(port)\(path)"
    }
    return routingParts(self) == routingParts(other)
  }
}
