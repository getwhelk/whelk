import Foundation
import WhelkCore

public struct DeviceSummary: Sendable, Equatable {
  public enum Kind: Sendable, Equatable {
    case apns
    case unifiedPush
    case unknown

    init(wire: String) {
      switch wire {
      case "apns": self = .apns
      case "unified_push": self = .unifiedPush
      default: self = .unknown
      }
    }
  }

  public let kind: Kind
  public let bundleID: String
  public let registeredAt: Date

  public init(kind: Kind, bundleID: String, registeredAt: Date) {
    self.kind = kind
    self.bundleID = bundleID
    self.registeredAt = registeredAt
  }
}

public enum DeviceListClient {
  public static func list(
    baseURL: URL, token: String?, urlSession: URLSession? = nil, timeout: TimeInterval = 10
  ) async throws -> [DeviceSummary] {
    let call = HubCall(
      method: "GET", path: "push/devices", query: [], body: nil, timeoutSeconds: UInt32(timeout),
      eventStream: false)
    let body = try await ServerCall.send(
      call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    return parse(body)
  }

  static func parse(_ body: String) -> [DeviceSummary] {
    (WhelkCore.hubDevices(body: body) ?? []).map { device in
      DeviceSummary(
        kind: DeviceSummary.Kind(wire: device.kind),
        bundleID: device.bundleId,
        registeredAt: Date(timeIntervalSince1970: TimeInterval(device.registeredAt))
      )
    }
  }
}
