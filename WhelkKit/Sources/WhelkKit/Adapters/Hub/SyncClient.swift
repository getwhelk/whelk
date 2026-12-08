import Foundation
import WhelkCore

public struct SyncClient: Sendable {
  public static let requestTimeout: TimeInterval = TimeInterval(serverRequestSeconds())

  public typealias StoredSegment = WhelkCore.StoredSegment

  public static func postSegment(
    baseURL: URL, space: String, conversationTag: String, deviceTag: String, seq: UInt64,
    sealed: Data, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> UInt64 {
    let body = try await ServerCall.send(
      syncSegmentCall(
        space: space, conversationTag: conversationTag, deviceTag: deviceTag, seq: seq,
        sealed: sealed),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    guard let cursor = syncCursor(body: body) else { throw AdapterError.serverAnswerUnreadable }
    return cursor
  }

  public static func postBatch(
    baseURL: URL, space: String, body: String, token: String? = nil,
    urlSession: URLSession? = nil, timeout: TimeInterval = requestTimeout
  ) async throws {
    _ = try await ServerCall.send(
      syncBatchCall(space: space, body: body), baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  public static func listSegments(
    baseURL: URL, space: String, since: UInt64, limit: Int = Int(syncPageLimit()),
    wait: UInt64 = 0, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> (segments: [StoredSegment], next: UInt64) {
    var call = syncListCall(space: space, since: since, limit: UInt32(clamping: limit))
    if wait > 0 {
      call.query.append(HubQuery(name: "wait", value: String(wait)))
    }
    let callTimeout = wait > 0 ? max(timeout, TimeInterval(wait / 1000) + 10) : timeout
    let body = try await ServerCall.send(
      call, baseURL: baseURL, token: token, urlSession: urlSession, timeout: callTimeout)
    guard let page = syncSegments(body: body) else { throw AdapterError.serverAnswerUnreadable }
    return (page.segments, page.next)
  }

  public static func createLink(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> String {
    let body = try await ServerCall.send(
      syncCreateLinkCall(), baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
    guard let link = syncLink(body: body) else { throw AdapterError.serverAnswerUnreadable }
    return link
  }

  public static func putSlot(
    baseURL: URL, link: String, slot: String, data: Data, token: String? = nil,
    urlSession: URLSession? = nil, timeout: TimeInterval = requestTimeout
  ) async throws {
    _ = try await ServerCall.send(
      syncPutSlotCall(link: link, slot: slot, data: data), baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  public static func getSlot(
    baseURL: URL, link: String, slot: String, token: String? = nil,
    urlSession: URLSession? = nil, timeout: TimeInterval = requestTimeout
  ) async throws -> Data? {
    let body = try await ServerCall.send(
      syncGetSlotCall(link: link, slot: slot), baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    switch syncSlot(body: body) {
    case .filled(let data): return data
    case .empty: return nil
    case .unreadable: throw AdapterError.serverAnswerUnreadable
    }
  }

  public static func closeLink(
    baseURL: URL, link: String, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws {
    _ = try await ServerCall.send(
      syncCloseLinkCall(link: link), baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
  }

  public static func activity(
    baseURL: URL, token: String? = nil, urlSession: URLSession? = nil,
    timeout: TimeInterval = requestTimeout
  ) async throws -> Bool {
    let body = try await ServerCall.send(
      syncActivityCall(), baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
    guard let active = syncActivity(body: body) else { throw AdapterError.serverAnswerUnreadable }
    return active
  }
}
