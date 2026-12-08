import Foundation

public struct OverlayEnrollment: Sendable {
  public struct Answer: Sendable, Equatable {
    public let address: String
    public let prefix: String
    public let serverPublicKey: String
    public let serverEndpoint: String
    public let reach: String
  }

  public struct Refusal: Error, Sendable {
    public let sentence: String
  }

  private let session: WhelkURLSession

  public init(session: WhelkURLSession = WhelkURLSession(.shared)) {
    self.session = session
  }

  public func enroll(baseURL: URL, token: String?, deviceID: String, publicKey: String) async throws
    -> Answer
  {
    var request = URLRequest(url: baseURL.appending(path: "net/peers"))
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    if let token, !token.isEmpty {
      request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    }
    request.httpBody = try JSONSerialization.data(
      withJSONObject: ["device_id": deviceID, "public_key": publicKey])

    let (data, response) = try await session.data(for: request)
    let body = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
      throw Refusal(sentence: OverlayEnrollment.sentence(from: body))
    }
    guard let answer = OverlayEnrollment.answer(from: body) else {
      throw Refusal(sentence: OverlayEnrollment.incomplete)
    }
    return answer
  }

  public func openPort(baseURL: URL, token: String?) async -> String {
    var request = URLRequest(url: baseURL.appending(path: "net/peers/reachability"))
    request.httpMethod = "POST"
    if let token, !token.isEmpty {
      request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    }
    guard let (data, _) = try? await session.data(for: request),
      let body = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    else {
      return String(
        localized:
          "The server could not be asked to open the port. Is it still reachable?",
        bundle: .module,
        comment: "Shown when the reachability check cannot reach the server.")
    }
    if body["opened"] as? Bool == true {
      let port = body["port"] as? String ?? ""
      let how = body["how"] as? String ?? ""
      return String(
        localized: "\(how) opened \(port), so this server can be reached from outside.",
        bundle: .module,
        comment: "Shown when the router opened the private network's port.")
    }
    return body["error"] as? String
      ?? String(
        localized: "The router was asked and said nothing this build understands.",
        bundle: .module,
        comment: "Shown when the router's answer to the reachability check cannot be read.")
  }

  public func leave(baseURL: URL, token: String?, deviceID: String) async throws {
    let encoded =
      deviceID.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? deviceID
    var request = URLRequest(url: baseURL.appending(path: "net/peers/\(encoded)"))
    request.httpMethod = "DELETE"
    if let token, !token.isEmpty {
      request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    }
    let (data, response) = try await session.data(for: request)
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
      let body = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
      throw Refusal(sentence: OverlayEnrollment.sentence(from: body))
    }
  }

  public static func answer(from body: [String: Any]) -> Answer? {
    guard let address = body["address"] as? String,
      let prefix = body["prefix"] as? String,
      let serverPublicKey = body["server_public_key"] as? String,
      let serverEndpoint = body["server_endpoint"] as? String
    else { return nil }
    return Answer(
      address: address, prefix: prefix, serverPublicKey: serverPublicKey,
      serverEndpoint: serverEndpoint, reach: body["reach"] as? String ?? "solo")
  }

  public static func sentence(from body: [String: Any]) -> String {
    if let said = body["error"] as? String, !said.isEmpty { return said }
    return String(
      localized: "The server refused to put this device on its private network.",
      bundle: .module,
      comment: "Shown when the private network enrollment fails with no reason given.")
  }

  public static var incomplete: String {
    String(
      localized:
        "The server answered without an address, so this device did not join. Check that it is running a private network.",
      bundle: .module,
      comment: "Shown when the enrollment answer is missing fields the tunnel needs.")
  }
}
