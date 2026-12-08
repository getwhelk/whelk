import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Adopting the Apple record")
struct RecordAdoptionTests {
  private struct Manifest: Decodable {
    struct Event: Decodable {
      var device: String
      var seq: Int64
      var timestamp_ms: Int64
      var type: String
    }

    struct Seal: Decodable {
      var signature: String
      var state: String
    }

    struct Conversation: Decodable {
      var id: String
      var title: String
      var created_at_ms: Int64
      var updated_at_ms: Int64
      var events: [Event]
      var seal: Seal
    }

    var conversations: [Conversation]
    var device_seed_hex: String
    var key_bytes_hex: String
    var tables: [String: Int]
  }

  private static let fixtures = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .appendingPathComponent("whelk-record/tests/fixtures")

  private struct Adopted {
    let path: String
    let secrets: InMemorySecretStore
    let devices: InMemorySecretStore
    let manifest: Manifest

    func open() throws -> WhelkRecord {
      try WhelkRecord.open(path: path, secrets: secrets, deviceSecrets: devices)
    }

    func remove() {
      for file in [path] + WhelkRecord.companionPaths(for: path) {
        try? FileManager.default.removeItem(atPath: file)
      }
    }
  }

  private func adopted() throws -> Adopted {
    let manifest = try JSONDecoder().decode(
      Manifest.self,
      from: Data(
        contentsOf: Self.fixtures.appendingPathComponent("apple-grdb-v21.sqlite.json")))
    let path = FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-adopt-\(UUID().uuidString).sqlite").path
    try FileManager.default.copyItem(
      atPath: Self.fixtures.appendingPathComponent("apple-grdb-v21.sqlite").path, toPath: path)
    let secrets = InMemorySecretStore()
    try secrets.setSecret(
      String(decoding: try #require(Self.bytes(manifest.key_bytes_hex)), as: UTF8.self),
      for: DatabaseKey.account)
    let devices = InMemorySecretStore()
    try devices.setSecret(manifest.device_seed_hex, for: DeviceKey.account)
    return Adopted(path: path, secrets: secrets, devices: devices, manifest: manifest)
  }

  private static func bytes(_ hex: String) -> Data? {
    var bytes = Data()
    var index = hex.startIndex
    while index < hex.endIndex {
      let next = hex.index(index, offsetBy: 2, limitedBy: hex.endIndex) ?? hex.endIndex
      guard let byte = UInt8(hex[index..<next], radix: 16) else { return nil }
      bytes.append(byte)
      index = next
    }
    return bytes
  }

  @Test("the conversations, their events and their seals read back through the facade")
  func theRecordReadsBack() throws {
    let fixture = try adopted()
    defer { fixture.remove() }
    let record = try fixture.open()
    let store = ConversationStore(record: record, projector: RustProjector())

    let conversations = try store.conversations()
    #expect(conversations.map(\.id.rawValue) == fixture.manifest.conversations.map(\.id))
    for expected in fixture.manifest.conversations {
      let id = ConversationID(expected.id)
      let conversation = try #require(try store.conversation(id: id))
      #expect(conversation.title == expected.title)
      #expect(
        conversation.createdAt == Date(timeIntervalSince1970: Double(expected.created_at_ms) / 1000)
      )
      #expect(
        conversation.updatedAt == Date(timeIntervalSince1970: Double(expected.updated_at_ms) / 1000)
      )

      let events = try store.events(for: id)
      #expect(events.map(\.seq) == expected.events.map(\.seq))
      #expect(events.map(\.device) == expected.events.map(\.device))
      #expect(events.map(\.event.typeTag) == expected.events.map(\.type))
      #expect(
        events.map(\.timestamp)
          == expected.events.map { Date(timeIntervalSince1970: Double($0.timestamp_ms) / 1000) })

      let report = try store.sealReport(for: id)
      #expect(report.state == .intact)
      #expect(report.signature == .signed)
      #expect(expected.seal.state == "intact")
      #expect(expected.seal.signature == "signed")
    }

    #expect(try ServerStore(record: record, secrets: InMemorySecretStore()).servers().count == 1)
    #expect(try PresetStore(record: record).presets().count == 1)
    let projects = try ProjectStore(record: record)
    #expect(try projects.projects().count == 1)
    #expect(try MentionGrantStore(record: record).grants().count == 1)
  }

  @Test("an adopted conversation takes new events and keeps its seal")
  func anAdoptedConversationContinues() throws {
    let fixture = try adopted()
    defer { fixture.remove() }
    let sealed = try #require(fixture.manifest.conversations.first { $0.title == "Sealed" })
    let id = ConversationID(sealed.id)
    do {
      let store = ConversationStore(record: try fixture.open(), projector: RustProjector())
      let message = MessageID("after-adoption")
      try store.appendBatch(
        [
          .messageStart(MessageStart(messageID: message, role: .user)),
          .messageEnd(MessageEnd(messageID: message, stopReason: .natural)),
          .done(Done()),
        ], to: id)
    }

    let reopened = ConversationStore(record: try fixture.open(), projector: RustProjector())
    let events = try reopened.events(for: id)
    #expect(events.count == sealed.events.count + 3)
    #expect(events.suffix(3).map(\.seq) == [8, 9, 10])
    let report = try reopened.sealReport(for: id)
    #expect(report.state == .intact)
    #expect(report.signature == .signed)
  }
}
