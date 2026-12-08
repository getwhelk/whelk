import Foundation
import Testing

@testable import Whelk

@Suite struct TranscriptExportFileTests {
  @Test func onlyTheConversationBeingSharedIsOnDisk() throws {
    TranscriptExportFile.clear()

    let first = try TranscriptExportFile.write(title: "Shells", markdown: "# Shells\n")
    #expect(FileManager.default.fileExists(atPath: first.path))

    let second = try TranscriptExportFile.write(title: "Whelks", markdown: "# Whelks\n")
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
    let file = try TranscriptExportFile.write(title: "docs/plan", markdown: "# docs/plan\n")
    #expect(file.lastPathComponent == "docs-plan.md")

    let hidden = try TranscriptExportFile.write(title: ".notes", markdown: "# .notes\n")
    #expect(hidden.lastPathComponent == "notes.md")

    TranscriptExportFile.clear()
  }

  @Test func clearingBeforeAnythingIsWrittenIsQuiet() {
    TranscriptExportFile.clear()
    TranscriptExportFile.clear()
  }
}
