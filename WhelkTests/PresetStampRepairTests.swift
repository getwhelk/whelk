import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Preset stamp repair")
struct PresetStampRepairTests {

  private let store = PresetStore(record: try! WhelkRecord.inMemory())

  private func sample(_ name: String = "Terse reviewer") -> PresetRecord {
    PresetRecord(
      name: name,
      systemPrompt: "Review code. Be terse.",
      modelID: "qwen-coder",
      connectorIDs: ["github"],
      author: "duncan"
    )
  }

  private func sweep() -> PresetStampRepair.Outcome {
    PresetStampRepair.run(
      presets: store.presets, save: store.save, repairedStamp: repairedStamp(of:))
  }

  private func recordStuckOneSecondAhead() throws -> PresetRecord {
    let second = Date(timeIntervalSince1970: 1_770_000_000)
    var preset = sample()
    preset.exportedAt = second
    try store.save(preset)

    let stamped = try store.stampedForSharing(preset, stamp: stampForExport)
    #expect(stamped.fingerprint != nil)

    var damaged = try #require(try store.preset(id: preset.id))
    damaged.exportedAt = second.addingTimeInterval(1)
    try store.save(damaged)
    return damaged
  }

  @Test("an untouched preset reads as altered before the repair, and intact after")
  func repairsTheRace() throws {
    let damaged = try recordStuckOneSecondAhead()

    #expect(provenance(of: damaged) == .altered)

    #expect(sweep() == PresetStampRepair.Outcome(repaired: 1))

    let after = try #require(try store.preset(id: damaged.id))
    #expect(provenance(of: after) == .intact)
    #expect(after.exportedAt?.timeIntervalSince1970 == 1_770_000_000)
  }

  @Test("a preset that really was edited is left exactly as it is")
  func refusesToLaunderAnEdit() throws {
    var preset = sample("Edited")
    preset.exportedAt = Date(timeIntervalSince1970: 1_770_000_000)
    try store.save(preset)
    _ = try store.stampedForSharing(preset, stamp: stampForExport)

    var edited = try #require(try store.preset(id: preset.id))
    let keptStamp = edited.exportedAt
    edited.systemPrompt = "Review code. Be effusive."
    try store.save(edited)
    #expect(provenance(of: edited) == .altered)

    #expect(sweep() == PresetStampRepair.Outcome())

    let after = try #require(try store.preset(id: preset.id))
    #expect(provenance(of: after) == .altered)
    #expect(after.exportedAt == keptStamp)
    #expect(after.systemPrompt == "Review code. Be effusive.")
  }

  @Test("running it twice changes nothing the second time")
  func isIdempotent() throws {
    _ = try recordStuckOneSecondAhead()
    #expect(sweep() == PresetStampRepair.Outcome(repaired: 1))
    #expect(sweep() == PresetStampRepair.Outcome())
  }

  @Test("a preset with no fingerprint is not touched")
  func skipsUnstampedPresets() throws {
    var preset = sample("Never shared")
    preset.exportedAt = Date(timeIntervalSince1970: 1_770_000_000)
    try store.save(preset)

    #expect(sweep() == PresetStampRepair.Outcome())
    let after = try #require(try store.preset(id: preset.id))
    #expect(after.exportedAt?.timeIntervalSince1970 == 1_770_000_000)
  }

  @Test("a preset that arrived from somebody else is repaired too")
  func repairsAnImportedPreset() throws {
    let damaged = try recordStuckOneSecondAhead()
    var imported = try #require(try store.preset(id: damaged.id))
    imported.origin = PresetArrival.url
    try store.save(imported)

    #expect(sweep() == PresetStampRepair.Outcome(repaired: 1))

    let after = try #require(try store.preset(id: damaged.id))
    #expect(provenance(of: after) == .intact)
    #expect(after.origin == PresetArrival.url, "the repair must not restate where it came from")
  }

  @Test("an imported file is repaired on the way in, not at the next launch")
  func repairsOnImport() throws {
    let damaged = try recordStuckOneSecondAhead()
    let file = store.exportable(damaged)
    #expect(file.exportedAt.timeIntervalSince1970 == 1_770_000_001)

    let record = try store.importPreset(repairingStamp(file), arrivedAs: PresetArrival.url)

    #expect(record.exportedAt?.timeIntervalSince1970 == 1_770_000_000)
    #expect(provenance(of: record) == .intact)
  }

  @Test("a file that is not the fault is imported exactly as it carried")
  func leavesAHealthyImportAlone() throws {
    var preset = sample("Sound")
    preset.exportedAt = Date(timeIntervalSince1970: 1_770_000_000)
    try store.save(preset)
    let file = try store.stampedForSharing(preset, stamp: stampForExport)

    let record = try store.importPreset(repairingStamp(file), arrivedAs: PresetArrival.url)

    #expect(record.exportedAt?.timeIntervalSince1970 == 1_770_000_000)
    #expect(provenance(of: record) == .intact)
  }

  private struct Refused: Error {}

  @Test("a table that cannot be read is not the same as a table with nothing wrong")
  func aReadFailureIsItsOwnAnswer() throws {
    let outcome = PresetStampRepair.run(
      presets: { throw Refused() }, save: { _ in }, repairedStamp: { _ in nil })
    #expect(outcome == PresetStampRepair.Outcome(repaired: 0, unrepaired: 0, unread: true))
  }

  @Test("a write that fails on a row proved repairable is counted, not swallowed")
  func aWriteFailureIsCounted() throws {
    let damaged = try recordStuckOneSecondAhead()
    let outcome = PresetStampRepair.run(
      presets: { [damaged] },
      save: { _ in throw Refused() },
      repairedStamp: repairedStamp(of:))

    #expect(outcome == PresetStampRepair.Outcome(repaired: 0, unrepaired: 1, unread: false))

    let after = try #require(try store.preset(id: damaged.id))
    #expect(after.exportedAt == damaged.exportedAt)
  }

  @Test("a healthy sweep reports neither failure")
  func aHealthySweepIsSilentOnBoth() throws {
    _ = try recordStuckOneSecondAhead()
    let outcome = sweep()
    #expect(outcome.unrepaired == 0)
    #expect(outcome.unread == false)
    #expect(outcome.repaired == 1)
  }
}
