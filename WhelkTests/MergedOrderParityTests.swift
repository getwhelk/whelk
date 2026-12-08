import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Merged (seq, device) order through the core")
struct MergedOrderParityTests {
  private struct Fixture: Decodable {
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
  }

  private func fixture() throws -> Fixture {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/merged-order.json")
    return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
  }

  @Test("the store reads the fixture in the order merge_log gives, and folds it through the core")
  func theStoreReadsTheMergeLogOrder() throws {
    let fixture = try fixture()
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    let id = ConversationID(fixture.conversation)
    for row in fixture.rows {
      try store.applyRemoteEvent(
        conversationID: id, device: row.device, seq: row.seq, timestampMillis: row.timestamp,
        typeTag: row.type, payload: row.event, chain: "")
    }

    let merged = mergeLog(
      entries: fixture.rows.map {
        MergeEntry(
          device: $0.device, seq: UInt64($0.seq), timestamp: $0.timestamp, eventJson: $0.event)
      })
    let read = try store.events(for: id)
    #expect(read.map { Fixture.Key(device: $0.device, seq: $0.seq) } == fixture.merged)
    #expect(read.map(\.payloadJSON) == merged.map(\.eventJson))
    #expect(try store.transcript(for: id).messages.map(\.id.rawValue) == fixture.messages)
  }
}
