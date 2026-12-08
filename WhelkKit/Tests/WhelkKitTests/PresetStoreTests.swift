import Foundation
import Testing

@testable import WhelkKit

@Suite("Presets")
struct PresetStoreTests {

  private func makeStore() throws -> PresetStore {
    PresetStore(record: try WhelkRecord.inMemory())
  }

  private let sample = PresetRecord(
    name: "Terse reviewer",
    systemPrompt: "Review code. Be terse.",
    serverID: ServerID("srv-local"),
    modelID: "qwen-coder",
    connectorIDs: ["local_files", "github"],
    author: "duncan"
  )

  @Test("a preset round-trips through storage, connector list included")
  func roundTrip() throws {
    let store = try makeStore()
    try store.save(sample)

    let loaded = try #require(try store.preset(id: sample.id))
    #expect(loaded.id == sample.id)
    #expect(loaded.name == sample.name)
    #expect(loaded.systemPrompt == sample.systemPrompt)
    #expect(loaded.serverID == sample.serverID)
    #expect(loaded.modelID == sample.modelID)
    #expect(loaded.author == sample.author)
    #expect(loaded.connectorIDs == ["local_files", "github"])
    #expect(abs(loaded.createdAt.timeIntervalSince(sample.createdAt)) < 0.001)
  }

  @Test("presets list newest first, and delete removes exactly one")
  func listAndDelete() throws {
    let store = try makeStore()
    let older = PresetRecord(name: "Older", createdAt: Date(timeIntervalSince1970: 1))
    let newer = PresetRecord(name: "Newer", createdAt: Date(timeIntervalSince1970: 2))
    try store.save(older)
    try store.save(newer)

    #expect(try store.presets().map(\.name) == ["Newer", "Older"])
    try store.delete(id: older.id)
    #expect(try store.presets().map(\.name) == ["Newer"])
  }

  @Test("an exported preset carries no local ids")
  func exportDropsLocalIDs() throws {
    let store = try makeStore()
    let data = try store.encode(sample, stamp: { $0 })
    let text = String(decoding: data, as: UTF8.self)

    #expect(!text.contains(sample.id.rawValue))
    #expect(!text.contains("srv-local"))
    #expect(text.contains("Terse reviewer"))
    #expect(text.contains("qwen-coder"))
    #expect(text.contains("duncan"))
  }

  @Test("a preset survives an export and import round trip")
  func shareRoundTrip() throws {
    let store = try makeStore()
    let imported = try store.importPreset(
      try store.decode(try store.encode(sample, stamp: { $0 })), arrivedAs: PresetArrival.url)

    #expect(imported.name == sample.name)
    #expect(imported.systemPrompt == sample.systemPrompt)
    #expect(imported.connectorIDs == sample.connectorIDs)
    #expect(imported.author == "duncan")
    #expect(imported.id != sample.id)
    #expect(imported.serverID == nil)
    #expect(imported.modelID == "qwen-coder")
  }

  @Test("importing the same file twice makes two presets, never an overwrite")
  func importsDoNotClobber() throws {
    let store = try makeStore()
    let data = try store.encode(sample, stamp: { $0 })
    try store.importPreset(try store.decode(data), arrivedAs: PresetArrival.url)
    try store.importPreset(try store.decode(data), arrivedAs: PresetArrival.url)

    #expect(try store.presets().count == 2)
  }

  @Test("a newer file version is refused rather than partly read")
  func refusesNewerVersion() throws {
    let store = try makeStore()
    var future = store.exportable(sample)
    future.version = SharedPreset.currentVersion + 1
    let encoder = JSONEncoder()
    encoder.dateEncodingStrategy = .iso8601
    let data = try encoder.encode(future)

    #expect(throws: PresetImportError.unsupportedVersion(SharedPreset.currentVersion + 1)) {
      try store.decode(data)
    }
  }

  @Test("a breaking future version still says update the app, not malformed")
  func versionBeatsShape() throws {
    let store = try makeStore()
    let futureShape = Data(#"{"version":99,"somethingEntirelyNew":true}"#.utf8)

    #expect(throws: PresetImportError.unsupportedVersion(99)) {
      try store.decode(futureShape)
    }
    #expect(PresetImportError.unsupportedVersion(99).userMessage.contains("Update the app"))
  }

  @Test("malformed bytes are an actionable error, not a crash")
  func refusesMalformed() throws {
    let store = try makeStore()
    #expect(throws: PresetImportError.malformed) {
      try store.decode(Data("not a preset".utf8))
    }
    #expect(PresetImportError.malformed.userMessage.contains("Whelk preset"))
  }

  private var arrived: SharedPreset {
    SharedPreset(
      name: "Shared reviewer",
      systemPrompt: "Review code. Be terse.",
      modelID: "qwen-coder",
      connectorIDs: ["github"],
      author: "someone else",
      exportedAt: Date(timeIntervalSince1970: 1_700_000_000),
      origin: "team",
      fingerprint: "e3b0c44298fc1c14",
      signedBy: "Acme",
      signature: "c2ln"
    )
  }

  @Test("an imported preset keeps the author's attestation")
  func importKeepsAttestation() throws {
    let store = try makeStore()
    let imported = try store.importPreset(arrived, arrivedAs: PresetArrival.url)

    #expect(imported.fingerprint == "e3b0c44298fc1c14")
    #expect(imported.signedBy == "Acme")
    #expect(imported.signature == "c2ln")
    #expect(imported.exportedAt == Date(timeIntervalSince1970: 1_700_000_000))
  }

  @Test("the importer records how the file arrived, not what the file claims")
  func importIgnoresClaimedOrigin() throws {
    let store = try makeStore()
    let imported = try store.importPreset(arrived, arrivedAs: PresetArrival.url)
    #expect(imported.origin == "url")
    #expect(arrived.origin == "team")

    let asTeam = try store.importPreset(arrived, arrivedAs: PresetArrival.team)
    #expect(asTeam.origin == "team")
  }

  @Test("provenance survives storage rather than only the import call")
  func provenanceRoundTripsThroughTheDatabase() throws {
    let store = try makeStore()
    let imported = try store.importPreset(arrived, arrivedAs: PresetArrival.url)

    let loaded = try #require(try store.preset(id: imported.id))
    #expect(loaded.origin == "url")
    #expect(loaded.fingerprint == "e3b0c44298fc1c14")
    #expect(loaded.signedBy == "Acme")
    #expect(loaded.signature == "c2ln")
    #expect(loaded.exportedAt == Date(timeIntervalSince1970: 1_700_000_000))
  }

  @Test("sharing an imported preset onward reproduces the file it came from")
  func exportOfAnImportedPresetIsUnchanged() throws {
    let store = try makeStore()
    let imported = try store.importPreset(arrived, arrivedAs: PresetArrival.url)

    let out = store.exportable(try #require(try store.preset(id: imported.id)))
    #expect(out.exportedAt == arrived.exportedAt)
    #expect(out.fingerprint == arrived.fingerprint)
    #expect(out.signedBy == arrived.signedBy)
    #expect(out.signature == arrived.signature)
    #expect(out.author == arrived.author)
    #expect(out.connectorIDs == arrived.connectorIDs)
  }

  @Test("a preset written here has no time until one is exported")
  func locallyMadePresetHasNoStoredTime() throws {
    let store = try makeStore()
    try store.save(sample)

    let out = store.exportable(sample)
    #expect(out.fingerprint == nil)
    #expect(abs(out.exportedAt.timeIntervalSinceNow) < 5)
  }

  @Test("exporting the same preset twice writes the same fingerprint")
  func exportIsStableAcrossCalls() throws {
    let store = try makeStore()
    try store.save(sample)

    let first = try store.encode(sample, stamp: fakeStamp)
    let second = try store.encode(
      try #require(try store.preset(id: sample.id)), stamp: fakeStamp)
    #expect(first == second)

    let stored = try #require(try store.preset(id: sample.id))
    #expect(stored.fingerprint == "fake-fingerprint")
    #expect(stored.origin == PresetArrival.handMade)
    #expect(stored.exportedAt != nil)
  }

  @Test("a stamp minted at the end of a second still exports stably")
  func exportIsStableWhenMintedAtASecondBoundary() throws {
    let store = try makeStore()
    try store.save(sample)

    let boundary = Date(timeIntervalSince1970: 1_770_000_000.9997)

    let first = try store.encode(sample, stamp: fakeStamp, now: boundary)
    let second = try store.encode(
      try #require(try store.preset(id: sample.id)), stamp: fakeStamp)
    #expect(first == second)

    let record = try #require(try store.preset(id: sample.id))
    let stored = try #require(record.exportedAt)
    #expect(stored.timeIntervalSince1970 == 1_770_000_000)
  }

  @Test("the whole second matches what the file writes, on both sides of 1970")
  func wholeSecondMatchesTheWireOnBothSidesOfEpoch() throws {
    for seconds in [-1.5, -0.5, -0.0001, 0.0, 0.5, 1.5, 1_770_000_000.9997] {
      let date = Date(timeIntervalSince1970: seconds)
      let truncated = PresetStore.wholeSecond(date)
      #expect(truncated.timeIntervalSince1970 == Double(Int(seconds)))
    }
  }

  @Test("the exported_at column holds a whole second whoever writes it")
  func storedStampIsAlwaysAWholeSecond() throws {
    let store = try makeStore()
    var record = sample
    record.exportedAt = Date(timeIntervalSince1970: 1_770_000_000.9997)
    try store.save(record)

    let loaded = try #require(try store.preset(id: record.id))
    let stored = try #require(loaded.exportedAt)
    #expect(stored.timeIntervalSince1970 == 1_770_000_000)
  }

  @Test("the stamp write-back truncates too, though it never builds a container")
  func stampWriteBackTruncates() throws {
    let store = try makeStore()
    var record = sample
    record.exportedAt = Date(timeIntervalSince1970: 1_770_000_000.9997)
    record.fingerprint = nil
    try store.save(record)

    _ = try store.stampedForSharing(record, stamp: fakeStamp)

    let loaded = try #require(try store.preset(id: record.id))
    let stored = try #require(loaded.exportedAt)
    #expect(stored.timeIntervalSince1970 == 1_770_000_000)
  }

  @Test("GRDB rounds a stored date to milliseconds, which is the premise of all of this")
  func grdbRoundsToMilliseconds() throws {
    let store = try makeStore()
    let base = 1_770_000_000.0

    for (fraction, expected) in [(0.9997, base + 1), (0.4, base), (0.0, base)] {
      let record = PresetRecord(
        name: "rounding-\(fraction)",
        createdAt: Date(timeIntervalSince1970: base + fraction))
      try store.save(record)
      let loaded = try #require(try store.preset(id: record.id))
      #expect(
        loaded.createdAt.timeIntervalSince1970.rounded(.towardZero) == expected,
        "a date at +\(fraction) should read back in the second \(expected)")
    }

    let precise = PresetRecord(
      name: "millisecond", createdAt: Date(timeIntervalSince1970: base + 0.25))
    try store.save(precise)
    let readBack = try #require(try store.preset(id: precise.id))
    #expect(
      abs(readBack.createdAt.timeIntervalSince1970 - (base + 0.25)) < 0.0005,
      "a quarter second must survive storage, or the column is not millisecond-resolution")
  }

  @Test("exporting a preset that was never saved does not create one")
  func exportDoesNotCreateARow() throws {
    let store = try makeStore()

    _ = try store.encode(sample, stamp: fakeStamp)

    #expect(try store.presets().isEmpty)
  }

  @Test("forwarding never overwrites the provenance a preset arrived with")
  func exportDoesNotRestampAnArrival() throws {
    let store = try makeStore()
    let imported = try store.importPreset(arrived, arrivedAs: PresetArrival.url)

    _ = try store.encode(imported, stamp: fakeStamp)

    let stored = try #require(try store.preset(id: imported.id))
    #expect(stored.fingerprint == "e3b0c44298fc1c14")
    #expect(stored.origin == PresetArrival.url)
    #expect(stored.exportedAt == Date(timeIntervalSince1970: 1_700_000_000))
  }

  private func fakeStamp(_ preset: SharedPreset) -> SharedPreset {
    guard preset.fingerprint == nil,
      preset.origin == nil || preset.origin == PresetArrival.handMade
    else { return preset }
    var out = preset
    out.origin = PresetArrival.handMade
    out.fingerprint = "fake-fingerprint"
    return out
  }

  @Test("an imported preset that is edited keeps the fingerprint it no longer matches")
  func editingDoesNotRewriteTheFingerprint() throws {
    let store = try makeStore()
    var imported = try store.importPreset(arrived, arrivedAs: PresetArrival.url)

    imported.systemPrompt = "Review code. Be effusive."
    try store.save(imported)

    let loaded = try #require(try store.preset(id: imported.id))
    #expect(loaded.fingerprint == "e3b0c44298fc1c14")
    #expect(loaded.systemPrompt == "Review code. Be effusive.")
  }

  @Test("a preset stored before provenance existed reads as nothing recorded")
  func preProvenanceRowsAreNilRatherThanBackfilled() throws {
    let store = try makeStore()
    try store.save(sample)

    let loaded = try #require(try store.preset(id: sample.id))
    #expect(loaded.origin == nil)
    #expect(loaded.fingerprint == nil)
    #expect(loaded.exportedAt == nil)
  }
}
