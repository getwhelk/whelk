import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite(
  .serialized,
  .enabled(
    if: ProcessInfo.processInfo.environment["WHELK_SPEED"] == "1",
    "The speed measurements run only when asked for. See docs/qa.md."))
struct RecordCostTests {
  private static let events = 10_000
  private static let page = 500
  private static let catchUp = 5_000

  private func temporaryPath() -> String {
    FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-record-cost-\(UUID().uuidString).sqlite")
      .path
  }

  private func remove(_ path: String) {
    for companion in [path] + WhelkRecord.companionPaths(for: path) {
      try? FileManager.default.removeItem(atPath: companion)
    }
  }

  private func store(at path: String) throws -> ConversationStore {
    let secrets = InMemorySecretStore()
    return ConversationStore(
      record: try WhelkRecord.open(path: path, secrets: secrets, deviceSecrets: secrets),
      projector: RustProjector())
  }

  private func delta(_ index: Int) -> SessionEvent {
    .messageDelta(.init(messageID: .init("m\(index / 3)"), channel: .text, text: "tok "))
  }

  private func deltaPayload(_ index: Int) -> String {
    #"{"type":"message_delta","message_id":"m\#(index / 3)","channel":"text","text":"tok "}"#
  }

  private func seeded(_ store: ConversationStore) throws -> ConversationID {
    let conversation = try store.createConversation(title: "A long conversation")
    let start = Date(timeIntervalSince1970: 1_700_000_000)
    try store.importEvents(
      (0..<Self.events).map { (start.addingTimeInterval(Double($0) / 1000), delta($0)) },
      to: conversation.id)
    return conversation.id
  }

  private func timed(_ work: () throws -> Void) rethrows -> Duration {
    let clock = ContinuousClock()
    let started = clock.now
    try work()
    return clock.now - started
  }

  private func report(_ name: String, _ samples: [Duration], unit: Duration = .microseconds(1)) {
    let sorted = samples.sorted()
    let at = { (fraction: Double) in
      sorted[max(Int((Double(sorted.count) * fraction).rounded(.up)), 1) - 1]
    }
    let label = unit == .microseconds(1) ? "us" : "ms"
    print(
      "\(name): n=\(sorted.count) p50 \(String(format: "%.1f", at(0.5) / unit)) \(label), p90 \(String(format: "%.1f", at(0.9) / unit)) \(label)"
    )
  }

  @Test func appendCostAtTenThousandEvents() throws {
    let path = temporaryPath()
    defer { remove(path) }
    let store = try store(at: path)
    let conversation = try seeded(store)
    let samples = try (0..<200).map { index in
      try timed { try store.append(delta(Self.events + index), to: conversation) }
    }
    report("record: one append at 10k events", samples)
  }

  @Test func batchAppendCostAtTenThousandEvents() throws {
    let path = temporaryPath()
    defer { remove(path) }
    let store = try store(at: path)
    let conversation = try seeded(store)
    let batch = (0..<32).map(delta)
    let samples = try (0..<50).map { _ in
      try timed { try store.appendBatch(batch, to: conversation) }
    }
    report("record: a 32-event appendBatch at 10k events", samples)
  }

  @Test func pageApplyCostOfAFiveThousandEventCatchUp() throws {
    let path = temporaryPath()
    defer { remove(path) }
    let store = try store(at: path)
    let conversation = ConversationID("c1")
    let samples = try (0..<(Self.catchUp / Self.page)).map { page in
      try timed {
        for index in page * Self.page..<(page + 1) * Self.page {
          try store.applyRemoteEvent(
            conversationID: conversation, device: "device-a", seq: Int64(index),
            timestampMillis: 1_700_000_000_000 + Int64(index), typeTag: "message_delta",
            payload: deltaPayload(index), chain: "chain")
        }
      }
    }
    #expect(try store.events(for: conversation).count == Self.catchUp)
    report("sync: apply one 500-event page into the record", samples, unit: .milliseconds(1))
  }
}
