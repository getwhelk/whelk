import Foundation
import Synchronization
import Testing

@testable import WhelkKit

private final class FoldCounts: Sendable {
  let batches = Mutex<[Int]>([])
  let fullFolds = Mutex(0)
}

private final class CountingFold: ResumableFold {
  private let counts: FoldCounts
  private var seen: [SessionEvent] = []

  init(counts: FoldCounts) {
    self.counts = counts
  }

  func apply(_ rows: [FoldRow]) throws -> TranscriptState {
    counts.batches.withLock { $0.append(rows.count) }
    seen += try rows.map {
      try JSONDecoder().decode(SessionEvent.self, from: Data($0.payload.utf8))
    }
    return ConversationProjection.reduce(seen)
  }
}

private struct CountingProjector: Projector {
  let counts = FoldCounts()

  func reduce(_ records: [EventRecord]) throws -> TranscriptState {
    counts.fullFolds.withLock { $0 += 1 }
    return ConversationProjection.reduce(records.map(\.event))
  }

  func makeResumableFold() -> (any ResumableFold)? { CountingFold(counts: counts) }
}

@Suite("One live transcript for each open conversation")
struct LiveTranscriptTests {
  private func temporaryPath() -> String {
    FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-live-\(UUID().uuidString).sqlite")
      .path
  }

  private func remove(_ path: String) {
    for file in [path] + WhelkRecord.companionPaths(for: path) {
      try? FileManager.default.removeItem(atPath: file)
    }
  }

  private func turn(_ id: String, _ text: String, role: Role) -> [SessionEvent] {
    let message = MessageID(id)
    return [
      .messageStart(MessageStart(messageID: message, role: role)),
      .messageDelta(MessageDelta(messageID: message, text: text)),
      .messageEnd(MessageEnd(messageID: message, stopReason: .natural)),
    ]
  }

  @Test("each read folds only the rows that arrived since the last read")
  func eachReadFoldsOnlyTheNewRows() async throws {
    let path = temporaryPath()
    defer { remove(path) }
    let projector = CountingProjector()
    let database = try WhelkRecord.open(
      path: path, secrets: InMemorySecretStore(), deviceSecrets: nil)
    let store = ConversationStore(record: database, projector: projector)
    let id = try store.createConversation().id
    try store.appendBatch(turn("u1", "hello", role: .user), to: id)

    let live = store.liveTranscript(for: id)
    _ = try await live.now()
    try store.appendBatch(turn("a1", "hi there", role: .assistant) + [.done(Done())], to: id)
    let state = try await live.now()
    let again = try await live.now()

    #expect(state == ConversationProjection.reduce(try store.events(for: id).map(\.event)))
    #expect(again == state)
    #expect(projector.counts.batches.withLock { $0 } == [3, 4, 0])
    #expect(projector.counts.fullFolds.withLock { $0 } == 0)
  }

  @Test("a second observer of the same conversation does not fold the log again")
  func aSecondObserverDoesNotRefold() async throws {
    let path = temporaryPath()
    defer { remove(path) }
    let projector = CountingProjector()
    let database = try WhelkRecord.open(
      path: path, secrets: InMemorySecretStore(), deviceSecrets: nil)
    let store = ConversationStore(record: database, projector: projector)
    let id = try store.createConversation().id
    try store.appendBatch(turn("u1", "hello", role: .user), to: id)
    let live = store.liveTranscript(for: id)

    for _ in 0..<2 {
      for try await state in live.updates() {
        #expect(state.messages.map(\.id.rawValue) == ["u1"])
        break
      }
    }

    #expect(projector.counts.batches.withLock { $0.reduce(0, +) } == 3)
    #expect(projector.counts.fullFolds.withLock { $0 } == 0)
  }
}
