import Foundation
import Synchronization
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("A Work session survives a server outage")
struct ArmedSessionFollowerTests {
  private final class Probe: Sendable {
    let cursors = Mutex<[Int]>([])
    let waits = Mutex<[TailWait?]>([])
    let pauses = Mutex<[UInt64]>([])
  }

  private static let done = #"{"type":"done"}"#
  private static let messageEnd =
    #"{"type":"message_end","message_id":"m1","stop_reason":"natural"}"#

  private func follower(
    store: ConversationStore,
    conversation: ConversationID,
    probe: Probe,
    answer: @escaping @Sendable (Int) -> (frames: [(String, Int)], cut: Error?)
  ) -> ArmedSessionFollower {
    ArmedSessionFollower(
      events: { cursor in
        let attempt = probe.cursors.withLock { cursors in
          cursors.append(cursor)
          return cursors.count
        }
        return AsyncThrowingStream { continuation in
          let (frames, cut) = answer(attempt)
          for (frame, seq) in frames {
            continuation.yield(WhelkHubAdapter.received(fromFrame: frame, seq: seq))
          }
          if let cut { continuation.finish(throwing: cut) }
        }
      },
      write: { events, cursor in
        _ = try store.appendFromAgent(events, to: conversation, cursor: cursor)
      },
      record: { event in
        _ = try? store.appendFromAgent([event], to: conversation, cursor: nil)
      },
      waiting: { wait in probe.waits.withLock { $0.append(wait) } },
      pause: { millis in probe.pauses.withLock { $0.append(millis) } },
      now: { 0 }
    )
  }

  @Test("seven failed reconnects show the wait and the session resumes from its cursor")
  func outageLongerThanThreeAttempts() async throws {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    let conversation = try store.createConversation(title: "Armed").id
    let probe = Probe()
    let unreachable = AdapterError.network(.cannotConnectToHost, description: "refused")
    let follower = follower(store: store, conversation: conversation, probe: probe) { attempt in
      switch attempt {
      case 1: ([(Self.messageEnd, 4)], unreachable)
      case 2...7: ([], unreachable)
      default: ([(Self.done, 5)], nil)
      }
    }

    let following = Task { await follower.follow(since: WhelkHubAdapter.replayFromStart) }
    let deadline = ContinuousClock.now + .seconds(10)
    while try store.conversation(id: conversation)?.agentCursor != 5,
      ContinuousClock.now < deadline
    {
      try await Task.sleep(for: .milliseconds(10))
    }
    let waits = probe.waits.withLock { $0 }
    following.cancel()
    await following.value

    #expect(probe.cursors.withLock { $0 } == [-1, 4, 4, 4, 4, 4, 4, 4])
    #expect(waits.map { $0?.attempt } == [2, 3, 4, 5, 6, 7, 8, nil])
    #expect(waits.compactMap { $0 }.allSatisfy { !$0.sentence.isEmpty })
    #expect(
      probe.pauses.withLock { $0 }.prefix(7) == [300, 600, 1_200, 2_400, 4_800, 9_600, 19_200])
    #expect(try store.conversation(id: conversation)?.agentCursor == 5)
    let recorded = try store.events(for: conversation)
    #expect(recorded.contains { if case .done = $0.event { true } else { false } })
    #expect(!recorded.contains { if case .error = $0.event { true } else { false } })
  }

  @Test("a session the server no longer has ends the tail with a record the person reads")
  func sessionGoneEndsTheTail() async throws {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    let conversation = try store.createConversation(title: "Armed").id
    let probe = Probe()
    let follower = follower(store: store, conversation: conversation, probe: probe) { _ in
      ([], AdapterError.http(status: 404, serverMessage: nil))
    }

    await follower.follow(since: 3)

    #expect(probe.cursors.withLock { $0 } == [3])
    let recorded = try store.events(for: conversation)
    #expect(recorded.count == 1)
    #expect(recorded.contains { if case .error = $0.event { true } else { false } })
  }

  @Test("the refusals that end a tail come from whelk-core")
  func refusalsComeFromTheCore() {
    #expect(ArmedSessionFollower.endsTheSession(AdapterError.http(status: 401, serverMessage: nil)))
    #expect(ArmedSessionFollower.endsTheSession(AdapterError.serverRefused(said: "No seat.")))
    #expect(
      !ArmedSessionFollower.endsTheSession(AdapterError.http(status: 502, serverMessage: nil)))
    #expect(
      !ArmedSessionFollower.endsTheSession(
        AdapterError.network(.cannotConnectToHost, description: "refused")))
  }
}
