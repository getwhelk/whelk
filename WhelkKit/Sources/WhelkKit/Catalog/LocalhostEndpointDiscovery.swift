import Foundation
import WhelkCore

#if canImport(Darwin)
  import Darwin
#endif

public struct LocalhostEndpointDiscovery: Sendable {
  public typealias Probe = @Sendable (URL) async -> Bool
  public typealias Identity = @Sendable (URL) async -> String?

  public static let whelkServerPort = 41235
  public static let whelkServerIdentityPath = ".well-known/whelk"

  private let host: String
  private let dialects: [Dialect]
  private let probe: Probe
  private let identity: Identity
  private let lanHosts: [String]

  public init(
    host: String = "127.0.0.1",
    dialects: [Dialect] = Dialect.allCases.filter { $0.defaultPort != nil },
    identity: @escaping Identity = LocalhostEndpointDiscovery.urlSessionIdentity,
    probe: @escaping Probe = LocalhostEndpointDiscovery.urlSessionProbe,
    subnetHosts: [String]? = nil
  ) {
    self.host = host
    self.dialects = dialects
    self.probe = probe
    self.identity = identity
    self.lanHosts = subnetHosts ?? Self.localSubnetHosts()
  }

  public func discover() -> AsyncStream<DiscoveredEndpoint> {
    AsyncStream { continuation in
      let lanHosts = self.lanHosts
      let work = Task { [host, dialects, probe, identity, lanHosts] in
        var byPort: [Int: [Dialect]] = [:]
        for dialect in dialects {
          for port in dialect.discoveryPorts { byPort[port, default: []].append(dialect) }
        }
        await withTaskGroup(of: DiscoveredEndpoint?.self) { group in
          if let hub = URL(string: "http://\(host):\(Self.whelkServerPort)") {
            group.addTask {
              guard let record = await identity(hub.appending(path: Self.whelkServerIdentityPath)),
                Self.isWhelkServerAnswer(record)
              else {
                return nil
              }
              return DiscoveredEndpoint(
                name: "Whelk Server (\(host):\(Self.whelkServerPort))",
                url: hub,
                suggestedDialect: .generic,
                isWhelkServer: true
              )
            }
          }
          for lanHost in lanHosts {
            guard let hub = URL(string: "http://\(lanHost):\(Self.whelkServerPort)") else {
              continue
            }
            group.addTask {
              guard let record = await identity(hub.appending(path: Self.whelkServerIdentityPath)),
                Self.isWhelkServerAnswer(record)
              else { return nil }
              return DiscoveredEndpoint(
                name: "Whelk Server (\(lanHost):\(Self.whelkServerPort))",
                url: hub,
                suggestedDialect: .generic,
                isWhelkServer: true
              )
            }
          }
          for (port, claimants) in byPort {
            guard let base = URL(string: "http://\(host):\(port)") else { continue }
            group.addTask {
              let modelsURL = base.appending(path: "\(claimants[0].apiPathPrefix)/models")
              guard await probe(modelsURL) else { return nil }

              let dialect = await Self.resolve(claimants, base: base, probe: probe)
              return DiscoveredEndpoint(
                name: "\(dialect.displayName) (\(host):\(port))",
                url: base,
                suggestedDialect: dialect
              )
            }
          }
          for await candidate in group {
            if let candidate { continuation.yield(candidate) }
          }
        }
        continuation.finish()
      }
      continuation.onTermination = { _ in work.cancel() }
    }
  }

  static func localSubnetHosts() -> [String] {
    var hosts: [String] = []
    var seen = Set<String>()
    var ifaddr: UnsafeMutablePointer<ifaddrs>?
    guard getifaddrs(&ifaddr) == 0 else { return [] }
    defer { freeifaddrs(ifaddr) }
    var cursor = ifaddr
    while let addr = cursor {
      cursor = addr.pointee.ifa_next
      let flags = Int32(addr.pointee.ifa_flags)
      guard (flags & Int32(IFF_UP)) != 0, (flags & Int32(IFF_LOOPBACK)) == 0,
        let sa = addr.pointee.ifa_addr, sa.pointee.sa_family == UInt8(AF_INET)
      else { continue }
      var buffer = [CChar](repeating: 0, count: Int(NI_MAXHOST))
      guard
        getnameinfo(
          sa, socklen_t(sa.pointee.sa_len), &buffer, socklen_t(buffer.count), nil, 0,
          NI_NUMERICHOST) == 0
      else { continue }
      let ip = String(cString: buffer)
      guard seen.insert(ip).inserted else { continue }
      for candidate in subnetHosts(localIp: ip) where seen.insert(candidate).inserted {
        hosts.append(candidate)
      }
    }
    return hosts
  }

  public static func isWhelkServerAnswer(_ body: String) -> Bool {
    guard let data = body.data(using: .utf8),
      let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    else { return false }
    return object["whelk"] as? String == "server"
  }

  static func resolve(_ claimants: [Dialect], base: URL, probe: Probe) async -> Dialect {
    guard claimants.count > 1 else { return claimants[0] }
    for claimant in claimants {
      guard let path = claimant.identityPath else { continue }
      if await probe(base.appending(path: path)) { return claimant }
    }
    return claimants.first { $0.identityPath == nil } ?? claimants[0]
  }

  public static let urlSessionIdentity: Identity = { url in
    var request = URLRequest(url: url)
    request.httpMethod = "GET"
    request.timeoutInterval = 1.5
    guard let (data, response) = try? await WhelkURLSession(.shared).data(for: request),
      response is HTTPURLResponse
    else { return nil }
    return String(decoding: data, as: UTF8.self)
  }

  public static let urlSessionProbe: Probe = { url in
    var request = URLRequest(url: url)
    request.httpMethod = "GET"
    request.timeoutInterval = 1.5
    do {
      let (_, response) = try await WhelkURLSession(.shared).data(for: request)
      guard let http = response as? HTTPURLResponse else { return false }
      return (200..<300).contains(http.statusCode)
    } catch {
      return false
    }
  }
}
