import Foundation

public struct AgentRouteProber: Sendable {
  public typealias Probe = @Sendable (URL) async -> Bool

  private let probe: Probe

  public init(probe: @escaping Probe = AgentRouteProber.urlSessionProbe) {
    self.probe = probe
  }

  public func firstReachable(of urls: [URL]) async -> (url: URL, index: Int)? {
    for (index, url) in urls.enumerated() where await probe(url) {
      return (url, index)
    }
    return nil
  }

  public static let urlSessionProbe: Probe = { url in
    var request = URLRequest(url: url)
    request.httpMethod = "GET"
    request.timeoutInterval = 2.0
    let configuration = URLSessionConfiguration.ephemeral
    configuration.timeoutIntervalForRequest = 2.0
    configuration.waitsForConnectivity = false
    let session = URLSession(configuration: configuration)
    defer { session.finishTasksAndInvalidate() }
    do {
      let (_, response) = try await WhelkURLSession(session).data(for: request)
      return response is HTTPURLResponse
    } catch {
      return false
    }
  }
}
