import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("Field write wire fixture")
struct FieldWritesFixtureTests {
  private func lines() throws -> [String] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/field-writes.jsonl")
    return try String(contentsOf: url, encoding: .utf8)
      .split(separator: "\n")
      .map(String.init)
  }

  @Test("every shared field write decodes and encodes back byte for byte")
  func everyWriteRoundTrips() throws {
    let all = try lines()
    #expect(all.count == 12, "the shared field-write fixture changed; update all three suites")
    for (index, line) in all.enumerated() {
      let write = try #require(
        decodeFieldWrite(plaintext: Data(line.utf8), device: "device-a", seq: UInt64(index + 1)),
        "line \(index + 1) decodes")
      #expect(String(decoding: encodeFieldWrite(write: write), as: UTF8.self) == line)
    }
  }

  @Test("the fixture names the synced settings and every preset field")
  func namesTheSyncedFields() throws {
    let writes = try lines().compactMap {
      decodeFieldWrite(plaintext: Data($0.utf8), device: "device-a", seq: 1)
    }
    #expect(writes[0].scope == "setting")
    #expect(writes[0].id == "appearance")
    #expect(writes[0].value == "dark")
    #expect(writes[0].t == 1_759_500_000_000)
    #expect(writes[0].device == "device-a")
    #expect(writes[1].value == "Answer in short clauses.\nCite the record.")
    #expect(writes.filter { $0.scope == "setting" }.map(\.id) == syncedSettingKeys())
    #expect(
      writes.filter { $0.scope == "preset" }.map(\.field) == [
        "name", "system_prompt", "model_id", "connector_ids", "author", "created_at",
        "provenance", "removed",
      ])
    #expect(syncFieldsConversation() == "whelk.fields")

    let kept = writes.filter { $0.field != "removed" }
    let state = syncFieldsState(ledger: try #require(syncFieldsMerge(ledger: "", incoming: kept)))
    let preset = try #require(state.presets.first)
    #expect(preset.modelId == "qwen3.8-27b-mlx")
    #expect(preset.connectorIds == ["github", "fetch"])
    #expect(preset.author == nil)
    #expect(preset.createdAt == 1_759_400_000_000)
    #expect(preset.origin == "hand_made")
    #expect(preset.exportedAt == 1_759_400_000)
  }
}
