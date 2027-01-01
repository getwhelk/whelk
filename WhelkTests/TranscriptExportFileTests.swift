import Foundation
import Testing

@testable import Whelk

@Suite struct TranscriptExportFileTests {
  @Test func onlyTheConversationBeingSharedIsOnDisk() throws {
    TranscriptExportFile.clear()

    let first = try TranscriptExportFile.write(
      title: "Shells", body: "# Shells\n", fileExtension: "md")
    #expect(FileManager.default.fileExists(atPath: first.path))

    let second = try TranscriptExportFile.write(
      title: "Whelks", body: "# Whelks\n", fileExtension: "md")
    #expect(FileManager.default.fileExists(atPath: second.path))
    #expect(
      !FileManager.default.fileExists(atPath: first.path),
      "a differently-titled export must not survive the next one")

    let held = try FileManager.default.contentsOfDirectory(
      at: second.deletingLastPathComponent(), includingPropertiesForKeys: nil)
    #expect(held.count == 1)

    TranscriptExportFile.clear()
    #expect(!FileManager.default.fileExists(atPath: second.path))
  }

  @Test func theNameIsTheOneTheCoreGives() throws {
    let file = try TranscriptExportFile.write(
      title: "docs/plan", body: "# docs/plan\n", fileExtension: "md")
    #expect(file.lastPathComponent == "docs-plan.md")

    let hidden = try TranscriptExportFile.write(
      title: ".notes", body: "# .notes\n", fileExtension: "md")
    #expect(hidden.lastPathComponent == "notes.md")

    TranscriptExportFile.clear()
  }

  @Test func aJSONExportTakesTheJSONExtension() throws {
    TranscriptExportFile.clear()

    let file = try TranscriptExportFile.write(
      title: "Shells", body: "{\"title\":\"Shells\"}", fileExtension: "json")
    #expect(file.lastPathComponent == "Shells.json")
    #expect(file.pathExtension == "json")

    TranscriptExportFile.clear()
  }

  @Test func clearingBeforeAnythingIsWrittenIsQuiet() {
    TranscriptExportFile.clear()
    TranscriptExportFile.clear()
  }
}
