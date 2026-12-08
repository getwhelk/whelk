import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Each device seals its own rows")
struct TwoDeviceSealParityTests {
  private struct Fixture: Decodable {
    struct Row: Decodable {
      var device: String
      var seq: Int64
      var timestamp: Int64
      var type: String
      var event: String
      var chain: String
    }

    struct Signed: Decodable {
      var seq: Int64
      var chain: String
      var signature: String
    }

    struct Device: Decodable {
      var secret_key: String
      var device: String
      var head: String
      var seal: Signed
    }

    var conversation: String
    var devices: [Device]
    var rows: [Row]
    var whole_conversation_head: String
  }

  private func fixture() throws -> Fixture {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/two-device-seal.json")
    return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
  }

  private func secret(_ hex: String) -> Data {
    var bytes = Data()
    var index = hex.startIndex
    while index < hex.endIndex {
      let next = hex.index(index, offsetBy: 2)
      bytes.append(UInt8(hex[index..<next], radix: 16) ?? 0)
      index = next
    }
    return bytes
  }

  private func stored(_ fixture: Fixture, as id: ConversationID) throws -> ConversationStore {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    for row in fixture.rows {
      try store.applyRemoteEvent(
        conversationID: id, device: row.device, seq: row.seq, timestampMillis: row.timestamp,
        typeTag: row.type, payload: row.event, chain: row.chain)
    }
    return store
  }

  @Test("the fixture holds twelve rows from two devices")
  func theFixtureHoldsTwoDevices() throws {
    let fixture = try fixture()
    #expect(fixture.rows.count == 12)
    #expect(fixture.devices.count == 2)
    #expect(Set(fixture.rows.map(\.device)).count == 2)
  }

  @Test("each device seals the head of its own rows, read back from the store")
  func eachDeviceSealsItsOwnRows() throws {
    let fixture = try fixture()
    let id = ConversationID(fixture.conversation)
    let store = try stored(fixture, as: id)
    let rows = try store.sealedRows(for: id)
    #expect(rows.map(\.chain) == fixture.rows.map(\.chain))
    #expect(chainFor(rows: rows).last == fixture.whole_conversation_head)
    for device in fixture.devices {
      #expect(sealHeadFor(rows: rows, device: device.device) == device.head)
      let seal = try #require(sealRows(rows: rows, secretKey: secret(device.secret_key)))
      #expect(seal.device == device.device)
      #expect(seal.seq == UInt64(device.seal.seq))
      #expect(seal.chain == device.head)
      #expect(seal.signature == device.seal.signature)
      #expect(device.head != fixture.whole_conversation_head)
    }
  }

  @Test("the conversation verifies on both devices")
  func theConversationVerifiesOnBothDevices() throws {
    let fixture = try fixture()
    for device in fixture.devices {
      let id = ConversationID(fixture.conversation)
      let store = try stored(fixture, as: id)
      try store.putSeal(
        Seal(
          seq: UInt64(device.seal.seq), chain: device.seal.chain, device: device.device,
          signature: device.seal.signature),
        for: id)
      let report = try store.sealReport(for: id)
      #expect(report.state == .intact)
      #expect(report.signature == .signed)
    }
  }
}
