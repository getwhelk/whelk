import Foundation

public struct UpstreamAnswer: Sendable, Equatable {
  public var upstream: String?
  public var cloud: Bool

  public init(upstream: String?, cloud: Bool) {
    self.upstream = upstream
    self.cloud = cloud
  }

  public init?(response: URLResponse) {
    guard let http = response as? HTTPURLResponse,
      let exposure = http.value(forHTTPHeaderField: "X-Whelk-Exposure")?
        .trimmingCharacters(in: .whitespaces),
      !exposure.isEmpty
    else { return nil }
    let name = http.value(forHTTPHeaderField: "X-Whelk-Upstream")?
      .trimmingCharacters(in: .whitespaces)
    self.init(
      upstream: (name?.isEmpty ?? true) ? nil : name,
      cloud: exposure.lowercased() == "cloud"
    )
  }
}
