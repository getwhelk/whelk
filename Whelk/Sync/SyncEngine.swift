import Foundation
import WhelkKit

enum SyncEngine {
  struct PulledSegment: Equatable {
    let conversation: String
    let device: String
    let seq: UInt64
    let plaintext: Data
  }

  enum EngineError: Error {
    case keyInvalid
  }

  static func push(
    baseURL: URL,
    token: String?,
    syncKey: Data,
    conversation: String,
    device: String,
    events: [(seq: UInt64, plaintext: Data)],
    urlSession: URLSession? = nil
  ) async throws {
    guard let space = syncSpaceId(syncKey: syncKey),
      let push = syncSealPush(
        syncKey: syncKey, conversation: conversation, device: device,
        events: events.map { SyncPlainSegment(seq: $0.seq, plaintext: $0.plaintext) })
    else { throw EngineError.keyInvalid }
    var batchRoute = true
    for batch in push.batches {
      if batchRoute {
        do {
          try await SyncClient.postBatch(
            baseURL: baseURL, space: space, body: batch.body, token: token,
            urlSession: urlSession)
          continue
        } catch AdapterError.http(let status, _)
          where syncBatchRouteMissing(status: UInt16(clamping: status))
        {
          batchRoute = false
        }
      }
      for segment in batch.segments {
        _ = try await SyncClient.postSegment(
          baseURL: baseURL, space: space, conversationTag: push.route.conversationTag,
          deviceTag: push.route.deviceTag, seq: segment.seq, sealed: segment.sealed,
          token: token, urlSession: urlSession)
      }
    }
  }

  static func pull(
    baseURL: URL,
    token: String?,
    syncKey: Data,
    since: UInt64,
    limit: Int = 500,
    wait: UInt64 = 0,
    urlSession: URLSession? = nil
  ) async throws -> (segments: [PulledSegment], next: UInt64) {
    guard let space = syncSpaceId(syncKey: syncKey) else { throw EngineError.keyInvalid }
    let page = try await SyncClient.listSegments(
      baseURL: baseURL, space: space, since: since, limit: limit, wait: wait, token: token,
      urlSession: urlSession)
    var opened: [PulledSegment] = []
    for segment in page.segments {
      if let result = syncOpenSegment(
        syncKey: syncKey, conversationTag: segment.conversationTag,
        deviceTag: segment.deviceTag, seq: segment.seq, sealed: segment.sealed)
      {
        opened.append(
          PulledSegment(
            conversation: result.conversation, device: result.device, seq: segment.seq,
            plaintext: result.plaintext))
      }
    }
    return (opened, page.next)
  }
}
