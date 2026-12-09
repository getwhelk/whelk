import Foundation
import Testing

@testable import WhelkKit

struct MergedOrderFixture: Decodable {
  struct Row: Decodable {
    var device: String
    var seq: Int64
    var timestamp: Int64
    var type: String
    var event: String
  }

  struct Key: Decodable, Equatable {
    var device: String
    var seq: Int64
  }

  var conversation: String
  var rows: [Row]
  var merged: [Key]
  var messages: [String]

  static func load() throws -> MergedOrderFixture {
    let url = try #require(
      Bundle.module.url(
        forResource: "merged-order", withExtension: "json", subdirectory: "Fixtures/wire"))
    return try JSONDecoder().decode(MergedOrderFixture.self, from: Data(contentsOf: url))
  }

  func apply(_ rows: [Row], to store: ConversationStore) throws {
    for row in rows {
      try store.applyRemoteEvent(
        conversationID: ConversationID(conversation), device: row.device, seq: row.seq,
        timestampMillis: row.timestamp, typeTag: row.type, payload: row.event, chain: "")
    }
  }
}

private final class RecordingFold: ResumableFold {
  private var events: [SessionEvent] = []

  func apply(_ batch: [FoldRow]) throws -> TranscriptState {
    events += try batch.map {
      try JSONDecoder().decode(SessionEvent.self, from: Data($0.payload.utf8))
    }
    return ConversationProjection.reduce(events)
  }
}

private struct ResumingProjector: Projector {
  func reduce(_ records: [EventRecord]) throws -> TranscriptState {
    ConversationProjection.reduce(records.map(\.event))
  }

  func makeResumableFold() -> (any ResumableFold)? { RecordingFold() }
}

@Suite("Merged (seq, device) order")
struct MergedOrderTests {
  @Test("the store reads two devices that wrote one seq in the merged order")
  func storeReadsTheMergedOrder() throws {
    let fixture = try MergedOrderFixture.load()
    #expect(fixture.rows.count == 12, "the merged-order fixture changed; update all three suites")
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    try fixture.apply(fixture.rows, to: store)
    let id = ConversationID(fixture.conversation)

    let keys = try store.events(for: id).map {
      MergedOrderFixture.Key(device: $0.device, seq: $0.seq)
    }
    #expect(keys == fixture.merged)
    #expect(
      try store.allEvents().map { MergedOrderFixture.Key(device: $0.device, seq: $0.seq) }
        == fixture.merged)
    #expect(try store.transcript(for: id).messages.map(\.id.rawValue) == fixture.messages)
  }

  @Test("an event that lands behind the folded tail refolds the transcript in the merged order")
  func aLateEventRefolds() async throws {
    let fixture = try MergedOrderFixture.load()
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: ResumingProjector())
    let first = fixture.rows.filter { $0.device == fixture.rows[0].device }
    let late = fixture.rows.filter { $0.device != fixture.rows[0].device }
    try fixture.apply(first, to: store)
    let id = ConversationID(fixture.conversation)

    let observation = store.liveTranscript(for: id).updates()
    let (stream, continuation) = AsyncStream<TranscriptState>.makeStream()
    let observer = Task {
      do {
        for try await state in observation {
          continuation.yield(state)
        }
      } catch {
      }
      continuation.finish()
    }
    let deadline = Task {
      try? await Task.sleep(for: .seconds(30))
      observer.cancel()
      continuation.finish()
    }
    defer {
      deadline.cancel()
      observer.cancel()
      continuation.finish()
    }

    var states = stream.makeAsyncIterator()
    let initial = try #require(await states.next())
    #expect(initial.messages.count == 3)
    try fixture.apply(late, to: store)
    var last = initial
    while let state = await states.next() {
      last = state
      if state.messages.count == fixture.messages.count { break }
    }
    #expect(last.messages.map(\.id.rawValue) == fixture.messages)
  }

  @Test("the latest event in the merged order decides whether a log needs repair")
  func repairReadsTheMergedTail() throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let id = ConversationID("c-repair")
    let low = "bfd79bee5730679daae2cb9af1636d0446509838c2474fffb5247d92ed89aa6c"
    let high = "dd5e8641af47e250fe2bdb2b4e4d0cb910154cee5c4122d814b5b7ce6b78f3bb"
    try store.applyRemoteEvent(
      conversationID: id, device: high, seq: 1, timestampMillis: 1, typeTag: "message_start",
      payload: #"{"type":"message_start","message_id":"a1","role":"assistant"}"#, chain: "")
    try store.applyRemoteEvent(
      conversationID: id, device: low, seq: 2, timestampMillis: 2, typeTag: "message_delta",
      payload: #"{"type":"message_delta","message_id":"a1","channel":"text","text":"hi"}"#,
      chain: "")
    try store.applyRemoteEvent(
      conversationID: id, device: high, seq: 2, timestampMillis: 3, typeTag: "done",
      payload: #"{"type":"done"}"#, chain: "")

    #expect(try store.transcript(for: id).isStreaming == false)
    #expect(try store.repairInterruptedConversations() == [])
    #expect(
      try store.events(for: id).count == 3, "a log at rest in the merged order is not repaired")
    #expect(try store.liveTurnState(for: id).running == false)
  }
}
