import Foundation
import WhelkCore

/// Probes a server and returns the shared readiness verdict from whelk-core.
/// The verdict, not the local code, decides whether a server is usable, so every
/// client agrees (tenet 5). A server is usable only once it answers, with a
/// valid credential, serving a model.
public enum ServerReadinessClient {
  public static func check(
    kind: ServerKind,
    baseURL: URL,
    token: String?,
    hasCredential: Bool,
    modelCount: Int = 0,
    modelsReachable: Bool = true,
    urlSession: URLSession? = nil,
    timeout: TimeInterval = 10
  ) async -> WhelkCore.ServerReadiness {
    switch kind {
    case .onDevice:
      return WhelkCore.evaluateServer(
        probe: probe(
          kind: kind, hasCredential: true, status: 0, body: "", models: 0, fallback: false))
    case .whelkHub:
      let (status, body) = await get(
        "app", baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
      var fallback = false
      if status == 0 {
        let (healthz, _) = await get(
          "healthz", baseURL: baseURL, token: nil, urlSession: urlSession, timeout: timeout)
        fallback = healthz != 0
      }
      return WhelkCore.evaluateServer(
        probe: probe(
          kind: kind, hasCredential: hasCredential, status: status, body: body, models: 0,
          fallback: fallback))
    default:
      // The caller lists the models on its side (it holds the adapter) and
      // passes the count. A failed list means the endpoint did not answer.
      guard modelsReachable else {
        return WhelkCore.evaluateServer(
          probe: probe(
            kind: kind, hasCredential: hasCredential, status: 0, body: "", models: 0,
            fallback: false))
      }
      return WhelkCore.evaluateServer(
        probe: probe(
          kind: kind, hasCredential: hasCredential, status: 200, body: "",
          models: UInt32(max(modelCount, 0)), fallback: false))
    }
  }

  private static func probe(
    kind: ServerKind, hasCredential: Bool, status: UInt16, body: String, models: UInt32,
    fallback: Bool
  ) -> WhelkCore.ReadinessProbe {
    WhelkCore.ReadinessProbe(
      kind: kind.rawValue, hasCredential: hasCredential, status: status, body: body,
      modelCount: models, reachedFallback: fallback)
  }

  private static func clamp(_ status: Int) -> UInt16 { UInt16(clamping: max(status, 0)) }

  private static func get(
    _ path: String, baseURL: URL, token: String?, urlSession: URLSession?, timeout: TimeInterval
  ) async -> (UInt16, String) {
    let call = HubCall(
      method: "GET", path: path, query: [], body: nil, timeoutSeconds: UInt32(timeout),
      eventStream: false)
    do {
      let body = try await ServerCall.send(
        call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
      return (200, body)
    } catch let AdapterError.http(status, serverMessage) {
      return (clamp(status), serverMessage ?? "")
    } catch {
      return (0, "")
    }
  }
}
