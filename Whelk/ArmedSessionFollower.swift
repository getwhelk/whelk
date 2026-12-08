import Foundation
import WhelkKit

struct TailWait: Equatable, Sendable {
  var attempt: Int
  var seconds: Int

  init(failures: UInt32, afterMillis: UInt64) {
    attempt = Int(failures) + 1
    seconds = Int((afterMillis + 999) / 1000)
  }

  var sentence: String {
    String(
      localized:
        "The server is not answering. Whelk tries again in \(seconds) s (try \(attempt)), and keeps the session.",
      comment:
        "Shown while a Work session waits to reconnect to the server. The first value is seconds, the second is the attempt number."
    )
  }
}

struct ArmedSessionFollower: Sendable {
  var events: @Sendable (Int) -> AsyncThrowingStream<WhelkHubAdapter.Received, Error>
  var write: @Sendable ([SessionEvent], Int?) throws -> Void
  var record: @Sendable (SessionEvent) -> Void
  var waiting: @Sendable (TailWait?) async -> Void
  var pause: @Sendable (UInt64) async -> Void = { millis in
    try? await Task.sleep(for: .milliseconds(millis))
  }
  var now: @Sendable () -> UInt64 = monotonicMillis

  static func endsTheSession(_ error: Error) -> Bool {
    switch error as? AdapterError {
    case .http(let status, let serverMessage):
      tailEndsOnRefusal(status: UInt16(clamping: status), body: serverMessage)
    case .serverRefused, .protocolMismatch:
      true
    default:
      false
    }
  }

  func follow(since: Int) async {
    let tail = SessionTail(since: Int64(since), nowMillis: now())
    var waited = false
    while !Task.isCancelled {
      do {
        for try await received in events(Int(tail.cursor())) {
          try Task.checkCancellation()
          if waited {
            waited = false
            await waiting(nil)
          }
          let decision = tail.received(
            eventJson: received.raw, seq: received.seq.map(Int64.init), nowMillis: now())
          guard await carryOut(decision, on: tail) else { return }
        }
        waited = true
        guard await carryOut(tail.streamEnded(nowMillis: now()), on: tail) else { return }
      } catch AdapterError.frameTooLarge {
        record(.error(AdapterError.frameTooLarge.sessionError(messageID: nil)))
        await waiting(nil)
        return
      } catch let error as AdapterError where Self.endsTheSession(error) {
        record(.error(error.sessionError(messageID: nil)))
        await waiting(nil)
        return
      } catch {
        guard !Task.isCancelled else { return }
        waited = true
        guard await carryOut(tail.transportFailed(nowMillis: now()), on: tail) else { return }
      }
    }
  }

  private func carryOut(_ decision: TailDecision, on tail: SessionTail) async -> Bool {
    switch decision {
    case .idle:
      return true
    case .stop(let reason):
      if let event = Self.decode(tailStoppedEventJson(reason: reason)) {
        record(event)
      }
      await waiting(nil)
      return false
    case .reconnect(_, let afterMillis):
      await waiting(TailWait(failures: tail.failures(), afterMillis: afterMillis))
      await pause(afterMillis)
      return true
    case .flush(let eventsJson, let cursor):
      guard !Task.isCancelled else { return false }
      let events = eventsJson.compactMap(Self.decode)
      guard events.count == eventsJson.count else { return false }
      do {
        try write(events, cursor.map(Int.init))
        return await carryOut(tail.writeSucceeded(nowMillis: now()), on: tail)
      } catch {
        return await carryOut(tail.writeFailed(nowMillis: now()), on: tail)
      }
    }
  }

  private static func decode(_ line: String) -> SessionEvent? {
    try? JSONDecoder().decode(SessionEvent.self, from: Data(line.utf8))
  }
}
