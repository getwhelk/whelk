import Foundation
import WhelkCore

public enum ManagedPolicyClient {
  public static func fetch(
    baseURL: URL, token: String?, urlSession: URLSession? = nil, timeout: TimeInterval = 10
  ) async -> String? {
    let call = HubCall(
      method: "GET", path: "enterprise/policy", query: [], body: nil,
      timeoutSeconds: UInt32(timeout), eventStream: false)
    return try? await ServerCall.send(
      call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
  }
}
