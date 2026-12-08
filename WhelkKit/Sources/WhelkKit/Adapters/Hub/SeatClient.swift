import Foundation
import WhelkCore

public struct SeatClient: Sendable {
  public static let requestTimeout: TimeInterval = TimeInterval(serverRequestSeconds())

  public typealias LicenseInfo = WhelkCore.LicenseInfo
  public typealias ServedModel = WhelkCore.ServedModel
  public typealias RenewableGrant = WhelkCore.RenewableGrant

  public static func accept(
    baseURL: URL, code: String, sub: String, token: String? = nil,
    urlSession: URLSession? = nil, timeout: TimeInterval = requestTimeout
  ) async throws -> String {
    let body = try await ServerCall.send(
      seatAcceptCall(code: code, sub: sub), baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    return try lease(body)
  }

  public static func invite(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> String {
    let body = try await ServerCall.send(
      rosterInviteCall(), baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
    guard let code = rosterInviteCode(body: body) else {
      throw AdapterError.http(status: -1, serverMessage: body)
    }
    return code
  }

  public static func inviteLink(baseURL: URL, code: String) -> String {
    encodeSeatInvite(invite: SeatInvite(url: baseURL.absoluteString, code: code, label: nil))
  }

  public static func renew(
    baseURL: URL, sub: String, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> String {
    let body = try await ServerCall.send(
      seatRenewCall(sub: sub), baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
    return try lease(body)
  }

  public static func license(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> LicenseInfo? {
    do {
      return licenseInfo(
        body: try await ServerCall.send(
          licenseCall(), baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout))
    } catch AdapterError.http(let status, _) where status == 404 {
      return nil
    }
  }

  public static func deviceKey(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async -> String? {
    let handshake = try? await WhelkHubAdapter.handshake(
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    let key = handshake?.devicePublicKey?.trimmingCharacters(in: .whitespacesAndNewlines)
    return (key?.isEmpty == false) ? key : nil
  }

  public static func mintPartnerGrant(
    baseURL: URL, partner: String, allowedModels: [String], ratePerMin: Int,
    expiresSeconds: Int, renewable: Bool = false, token: String? = nil,
    urlSession: URLSession? = nil, timeout: TimeInterval = requestTimeout
  ) async throws -> String {
    let body = try await ServerCall.send(
      partnerGrantCall(
        partner: partner, allowedModels: allowedModels, ratePerMin: Int64(ratePerMin),
        expiresSeconds: Int64(expiresSeconds), renewable: renewable),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    guard let grant = partnerGrant(body: body) else {
      throw AdapterError.http(status: -1, serverMessage: body)
    }
    return grant
  }

  public static func servedModels(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> [ServedModel] {
    WhelkCore.servedModels(
      body: try await ServerCall.send(
        servedModelsCall(), baseURL: baseURL, token: token, urlSession: urlSession,
        timeout: timeout))
  }

  public static func renewablePartnerGrants(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> [RenewableGrant] {
    renewableGrants(
      body: try await ServerCall.send(
        partnerGrantsCall(), baseURL: baseURL, token: token, urlSession: urlSession,
        timeout: timeout))
  }

  public static func revokePartnerGrant(
    baseURL: URL, id: String, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws {
    _ = try await ServerCall.send(
      revokePartnerGrantCall(id: id), baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
  }

  private static func lease(_ body: String) throws -> String {
    guard let lease = seatLease(body: body) else {
      throw AdapterError.http(status: -1, serverMessage: body)
    }
    return lease
  }
}

extension ServedModel {
  public var modelExposure: ModelExposure { exposure.flatMap(ModelExposure.init) ?? .unstated }
  public var cloud: Bool { modelExposure == .cloud }
}

extension RenewableGrant: Identifiable {}

enum ServerCall {
  static func send(
    _ call: HubCall, baseURL: URL, token: String?, urlSession: URLSession?,
    timeout: TimeInterval
  ) async throws -> String {
    var request = WhelkHubAdapter.request(call, baseURL: baseURL, bearer: token)
    request.timeoutInterval = timeout
    let session = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
    let waitDelegate = ConnectivityWaitDelegate(bound: .seconds(Int64(timeout)))
    let data: Data
    let response: URLResponse
    do {
      (data, response) = try await session.data(for: request, delegate: waitDelegate)
    } catch let urlError as URLError where AdapterError.isUnreachable(urlError, waitDelegate) {
      throw AdapterError.agentUnreachable(
        address: baseURL.hostPortDescription, seconds: Int(timeout),
        reason: AdapterError.unreachableReason(urlError))
    }
    waitDelegate.cancelCountdown()
    let body = String(decoding: data, as: UTF8.self)
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
      throw AdapterError.http(
        status: (response as? HTTPURLResponse)?.statusCode ?? -1, serverMessage: body)
    }
    return body
  }
}
