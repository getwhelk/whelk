import Foundation
import Testing

@testable import WhelkKit

private final class RecordingFold: ResumableFold {
  private var seen: [SessionEvent] = []
  private(set) var batches: [Int] = []
  var refuseNext = false

  func apply(_ rows: [FoldRow]) throws -> TranscriptState {
    if refuseNext {
      refuseNext = false
      throw LogDecodeError(detail: "refused")
    }
    batches.append(rows.count)
    seen += try rows.map {
      try JSONDecoder().decode(SessionEvent.self, from: Data($0.payload.utf8))
    }
    return ConversationProjection.reduce(seen)
  }
}

private final class FoldFactory {
  private(set) var made: [RecordingFold] = []

  func make() -> (any ResumableFold)? {
    let fold = RecordingFold()
    made.append(fold)
    return fold
  }
}

@Suite("A transcript folded in batches")
struct ResumableTranscriptTests {
  private func record(_ event: SessionEvent, seq: Int64, device: String = "")
    -> EventRecord
  {
    EventRecord(
      conversationID: ConversationID("c1"), seq: seq, timestamp: Date(), event: event,
      device: device
    )
  }

  private var log: [EventRecord] {
    let assistant = MessageID("a1")
    return [
      .messageStart(MessageStart(messageID: MessageID("u1"), role: .user)),
      .messageDelta(MessageDelta(messageID: MessageID("u1"), text: "hi")),
      .messageEnd(MessageEnd(messageID: MessageID("u1"), stopReason: .natural)),
      .messageStart(MessageStart(messageID: assistant, role: .assistant)),
      .messageDelta(MessageDelta(messageID: assistant, text: "hel")),
      .messageDelta(MessageDelta(messageID: assistant, text: "lo")),
      .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)),
      .done(Done()),
    ].enumerated().map { record($1, seq: Int64($0 + 1)) }
  }

  private func read(
    _ rows: [EventRecord],
    into resumable: ResumableTranscript,
    ifNotResumable fallback: () throws -> TranscriptState = { TranscriptState() }
  ) throws -> TranscriptState {
    let merged = rows.sorted { ($0.seq, $0.device) < ($1.seq, $1.device) }
    return try resumable.state(
      total: merged.count,
      after: { cursor in
        try merged.filter { row in
          cursor.map { (row.seq, row.device) > ($0.seq, $0.device) } ?? true
        }.map { try $0.foldRow() }
      },
      ifNotResumable: fallback)
  }

  @Test("arrives at the same state as one full fold, however it is split")
  func batchingMatchesTheFullFold() throws {
    let whole = ConversationProjection.reduce(log.map(\.event))
    for split in 0...log.count {
      let resumable = ResumableTranscript(makeFold: { RecordingFold() })
      let refuse: () throws -> TranscriptState = {
        Issue.record("must not fall back")
        return TranscriptState()
      }
      _ = try read(Array(log[..<split]), into: resumable, ifNotResumable: refuse)
      let state = try read(log, into: resumable, ifNotResumable: refuse)
      #expect(state == whole, "splitting at \(split) diverged")
    }
  }

  @Test("only the rows past the last one folded are handed to the fold")
  func onlyNewRowsAreFolded() throws {
    let factory = FoldFactory()
    let resumable = ResumableTranscript(makeFold: factory.make)
    _ = try read(Array(log[0..<3]), into: resumable)
    #expect(resumable.cursor == EventCursor(seq: 3, device: ""))
    _ = try read(log, into: resumable)
    #expect(resumable.cursor == EventCursor(seq: 8, device: ""))
    #expect(factory.made.count == 1)
    #expect(factory.made.first?.batches == [3, 5])
  }

  @Test("an empty batch changes nothing")
  func emptyBatchIsHarmless() throws {
    let resumable = ResumableTranscript(makeFold: { RecordingFold() })
    let first = try read(log, into: resumable)
    let again = try read(log, into: resumable)
    #expect(first == again)
    #expect(resumable.cursor == EventCursor(seq: 8, device: ""))
  }

  @Test("a read from an older snapshot keeps the newest state and does not refold")
  func anOlderSnapshotKeepsTheNewestState() throws {
    let factory = FoldFactory()
    let resumable = ResumableTranscript(makeFold: factory.make)
    let newest = try read(log, into: resumable)

    let older = try read(Array(log[0..<3]), into: resumable)

    #expect(older == newest)
    #expect(factory.made.count == 1)
    #expect(resumable.cursor == EventCursor(seq: 8, device: ""))
  }

  @Test("a refused batch falls back and does not half-apply")
  func refusalFallsBack() throws {
    let factory = FoldFactory()
    let resumable = ResumableTranscript(makeFold: factory.make)
    _ = try read(Array(log[0..<3]), into: resumable)

    factory.made.first?.refuseNext = true
    var fellBack = false
    _ = try read(log, into: resumable) {
      fellBack = true
      return ConversationProjection.reduce(self.log.map(\.event))
    }
    #expect(fellBack)
    #expect(resumable.cursor == EventCursor(seq: 3, device: ""))
  }

  @Test("no resumable fold means every read is a full fold")
  func noFoldAlwaysFallsBack() throws {
    let resumable = ResumableTranscript(makeFold: { nil })
    var falls = 0
    _ = try read(log, into: resumable) {
      falls += 1
      return TranscriptState()
    }
    _ = try read(log, into: resumable) {
      falls += 1
      return TranscriptState()
    }
    #expect(falls == 2)
    #expect(resumable.cursor == nil)
  }

  @Test("a row that lands behind the folded tail refolds from a fresh fold in the merged order")
  func aRowBehindTheTailRefolds() throws {
    let factory = FoldFactory()
    let resumable = ResumableTranscript(makeFold: factory.make)
    let own = [
      record(
        .messageStart(MessageStart(messageID: MessageID("u1"), role: .user)), seq: 1, device: "b"),
      record(
        .messageStart(MessageStart(messageID: MessageID("u3"), role: .user)), seq: 2, device: "b"),
    ]
    _ = try read(own, into: resumable)
    let late = record(
      .messageStart(MessageStart(messageID: MessageID("u2"), role: .user)), seq: 2, device: "a")

    let state = try read(own + [late], into: resumable)

    #expect(factory.made.count == 2, "a row behind the cursor starts a fresh fold")
    #expect(state.messages.map(\.id.rawValue) == ["u1", "u2", "u3"])
    #expect(resumable.cursor == EventCursor(seq: 2, device: "b"))
  }
}
