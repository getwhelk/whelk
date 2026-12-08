import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Preset format parity")
struct PresetFormatParityTests {
  private let store = PresetStore(record: try! WhelkRecord.inMemory())

  private func sample() -> PresetRecord {
    PresetRecord(
      name: "Reviewer",
      systemPrompt: "Be terse.",
      serverID: ServerID("server-1"),
      modelID: "qwen3-30b",
      connectorIDs: ["github", "notion"],
      author: "Duncan"
    )
  }

  @Test("a file Swift wrote decodes in the core, field for field")
  func swiftWritesWhatTheCoreReads() throws {
    let data = try store.encode(sample(), stamp: stampForExport)
    let decoded = decodePreset(text: String(decoding: data, as: UTF8.self))
    let preset = try #require(decoded.preset, "the core refused a file Swift wrote")

    #expect(preset.name == "Reviewer")
    #expect(preset.systemPrompt == "Be terse.")
    #expect(preset.modelId == "qwen3-30b")
    #expect(preset.author == "Duncan")
    #expect(preset.connectorIds == ["github", "notion"])
    #expect(!String(decoding: data, as: UTF8.self).contains("server-1"))
  }

  @Test("a file the core wrote decodes in Swift, field for field")
  func theCoreWritesWhatSwiftReads() throws {
    let text = encodePreset(
      preset: WhelkCore.SharedPreset(
        version: 1,
        name: "Reviewer",
        systemPrompt: "Be terse.",
        modelId: "qwen3-30b",
        connectorIds: ["github", "notion"],
        author: "Duncan",
        exportedAt: 1_700_000_000,
        origin: nil,
        fingerprint: nil,
        signedBy: nil,
        signature: nil
      )
    )
    let shared = try store.decode(Data(text.utf8))

    #expect(shared.name == "Reviewer")
    #expect(shared.systemPrompt == "Be terse.")
    #expect(shared.modelID == "qwen3-30b")
    #expect(shared.author == "Duncan")
    #expect(shared.connectorIDs == ["github", "notion"])
  }

  @Test("a camelCase file with a numeric export time reads on both sides")
  func bothReadCamelCaseWithANumericTime() throws {
    let apple = """
      {
          "version": 1,
          "name": "Reviewer",
          "systemPrompt": "Be terse.",
          "modelID": "qwen3-30b",
          "connectorIDs": ["github", "notion"],
          "author": "Duncan",
          "exportedAt": 1700000000
      }
      """

    let fromCore = try #require(decodePreset(text: apple).preset, "the core refused it")
    #expect(fromCore.exportedAt == 1_700_000_000)

    let shared = try store.decode(Data(apple.utf8))
    #expect(shared.systemPrompt == "Be terse.")
    #expect(shared.connectorIDs == ["github", "notion"])
    #expect(shared.exportedAt == Date(timeIntervalSince1970: 1_700_000_000))
  }

  @Test("a file with no export time reads on both sides")
  func bothReadAFileWithNoExportTime() throws {
    let bare = """
      {"version":1,"name":"Reviewer","system_prompt":"Be terse."}
      """

    let fromCore = try #require(decodePreset(text: bare).preset, "the core refused it")
    #expect(fromCore.exportedAt == 0)

    let shared = try store.decode(Data(bare.utf8))
    #expect(shared.exportedAt == Date(timeIntervalSince1970: 0))
  }

  @Test("both sides refuse a file with no system prompt")
  func bothRefuseAFileWithNoSystemPrompt() throws {
    let promptless = #"{"version":1,"name":"Reviewer","exported_at":1700000000}"#

    #expect(decodePreset(text: promptless).preset == nil, "the core accepted it")
    #expect(decodePreset(text: promptless).problem == .malformed)
    #expect(throws: (any Error).self) { _ = try store.decode(Data(promptless.utf8)) }
  }

  @Test("the legacy spelling still satisfies the requirement")
  func legacySpellingStillCarriesThePrompt() throws {
    let legacy = #"{"version":1,"name":"Reviewer","systemPrompt":"Be terse."}"#

    let fromCore = try #require(decodePreset(text: legacy).preset, "the core refused it")
    #expect(fromCore.systemPrompt == "Be terse.")

    let shared = try store.decode(Data(legacy.utf8))
    #expect(shared.systemPrompt == "Be terse.")
  }

  @Test("both sides ask for an update on a newer file")
  func bothAskForAnUpdate() throws {
    let future = #"{"version":99,"renamed_everything":true}"#

    let fromCore = decodePreset(text: future)
    #expect(fromCore.problem == .unsupportedVersion(version: 99))

    #expect(throws: PresetImportError.unsupportedVersion(99)) {
      _ = try store.decode(Data(future.utf8))
    }
  }

  @Test("both sides call junk malformed")
  func bothCallJunkMalformed() throws {
    for junk in ["", "{", "[]", "null"] {
      #expect(decodePreset(text: junk).preset == nil, "\(junk.debugDescription) decoded")
      #expect(throws: (any Error).self) { _ = try store.decode(Data(junk.utf8)) }
    }
  }
  @Test("provenance survives the boundary, spelled the same on both sides")
  func provenanceCrossesTheBoundary() throws {
    let stamped = stampPreset(
      preset: WhelkCore.SharedPreset(
        version: 1,
        name: "Reviewer",
        systemPrompt: "Be terse.",
        modelId: "qwen3-30b",
        connectorIds: ["github", "notion"],
        author: "Duncan",
        exportedAt: 1_700_000_000,
        origin: nil,
        fingerprint: nil,
        signedBy: nil,
        signature: nil
      ),
      origin: .team
    )
    let expected = try #require(stamped.fingerprint, "the core did not stamp one")

    let shared = try store.decode(Data(encodePreset(preset: stamped).utf8))
    #expect(shared.fingerprint == expected)
    #expect(shared.origin == "team")
  }

  @Test("an exported preset carries provenance the core would compute")
  func exportIsStamped() throws {
    let data = try store.encode(sample(), stamp: stampForExport)
    let decoded = try #require(
      decodePreset(text: String(decoding: data, as: UTF8.self)).preset,
      "the core refused a file Swift wrote"
    )

    let fingerprint = try #require(decoded.fingerprint, "nothing stamped it")
    #expect(decoded.origin == "hand_made")

    #expect(fingerprint == presetFingerprint(preset: decoded))

    #expect(String(decoding: data, as: UTF8.self).contains("\"hand_made\""))
  }

  @Test("an unstamped export is unrecorded rather than wrong")
  func unstampedIsUnrecorded() throws {
    let data = try store.encode(sample(), stamp: { $0 })
    let decoded = try #require(decodePreset(text: String(decoding: data, as: UTF8.self)).preset)
    #expect(decoded.fingerprint == nil)
    #expect(decoded.origin == nil)
  }

  @Test("the stored origin spellings are the core's own")
  func originSpellingsMatchTheCore() {
    #expect(PresetArrival.team == presetOriginWire(origin: .team))
    #expect(PresetArrival.url == presetOriginWire(origin: .url))
    #expect(PresetArrival.handMade == presetOriginWire(origin: .handMade))
  }

  @Test("a forwarded preset keeps everything the author attested")
  func forwardingKeepsTheAttestation() throws {
    let original = try store.encode(sample(), stamp: stampForExport)
    let imported = try store.importPreset(
      try store.decode(original), arrivedAs: PresetArrival.url)

    let forwarded = try store.encode(
      try #require(try store.preset(id: imported.id)), stamp: stampForExport)

    let before = try #require(decodePreset(text: String(decoding: original, as: UTF8.self)).preset)
    let after = try #require(decodePreset(text: String(decoding: forwarded, as: UTF8.self)).preset)

    #expect(after.name == before.name)
    #expect(after.systemPrompt == before.systemPrompt)
    #expect(after.modelId == before.modelId)
    #expect(after.connectorIds == before.connectorIds)
    #expect(after.author == before.author)
    #expect(after.exportedAt == before.exportedAt)
    #expect(after.version == before.version)
    #expect(after.fingerprint == before.fingerprint)
    #expect(after.signedBy == before.signedBy)
    #expect(after.signature == before.signature)

    #expect(after.fingerprint == presetFingerprint(preset: after))

    #expect(before.origin == "hand_made")
    #expect(after.origin == "url")
  }

  @Test("a stored preset still checks out against the core")
  func storedProvenanceStillVerifies() throws {
    let data = try store.encode(sample(), stamp: stampForExport)
    let imported = try store.importPreset(try store.decode(data), arrivedAs: PresetArrival.url)

    #expect(provenance(of: imported) == .intact)

    var edited = imported
    edited.systemPrompt = "Be effusive."
    #expect(provenance(of: edited) == .altered)
  }

  @Test("a preset stamped at the end of a second still verifies after a reload")
  func storedProvenanceSurvivesASecondBoundary() throws {
    let preset = sample()
    try store.save(preset)
    _ = try store.encode(
      preset, stamp: stampForExport,
      now: Date(timeIntervalSince1970: 1_770_000_000.9997))

    let reloaded = try #require(try store.preset(id: preset.id))
    #expect(provenance(of: reloaded) == .intact)
  }
}
