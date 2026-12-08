import Foundation
import Testing

@testable import WhelkKit

private final class DiffCollector: @unchecked Sendable {
  private let lock = NSLock()
  private var _diffs: [FileDiff] = []
  var diffs: [FileDiff] { lock.withLock { _diffs } }
  func add(_ diff: FileDiff) { lock.withLock { _diffs.append(diff) } }
}

@Suite("pi file diff")
struct PiFileDiffTests {

  @Test("an edit maps to a modified FileDiff with old/new lines and counts")
  func editDiff() throws {
    let diff = try #require(
      PiFileDiff.make(
        toolName: "edit",
        args: .object([
          "filePath": .string("src/a.swift"),
          "oldText": .string("let x = 1"),
          "newText": .string("let x = 2\nlet y = 3"),
        ])
      ))
    #expect(diff.file == "src/a.swift")
    #expect(diff.status == "modified")
    #expect(diff.deletions == 1)
    #expect(diff.additions == 2)
    #expect(diff.patch.contains("-let x = 1"))
    #expect(diff.patch.contains("+let x = 2"))
    #expect(diff.patch.contains("+let y = 3"))
  }

  @Test("a write maps to an added FileDiff whose additions are the content lines")
  func writeDiff() throws {
    let diff = try #require(
      PiFileDiff.make(
        toolName: "write",
        args: .object([
          "filePath": .string("new.txt"),
          "content": .string("one\ntwo\nthree"),
        ])
      ))
    #expect(diff.status == "added")
    #expect(diff.additions == 3)
    #expect(diff.deletions == 0)
  }

  @Test("read and bash produce no diff")
  func nonMutatingTools() {
    #expect(PiFileDiff.make(toolName: "bash", args: .object(["command": .string("ls")])) == nil)
    #expect(
      PiFileDiff.make(toolName: "read", args: .object(["filePath": .string("a.swift")])) == nil)
  }

  @Test("merging two edits to one file sums the counts")
  func merge() {
    let first = FileDiff(
      file: "a", patch: "--- a\n+++ a\n@@ -1,1 +1,1 @@\n-x\n+y", additions: 1, deletions: 1,
      status: "modified")
    let second = FileDiff(
      file: "a", patch: "--- a\n+++ a\n@@ -1,0 +1,1 @@\n+z", additions: 1, deletions: 0,
      status: "modified")
    let merged = PiFileDiff.merge(first, second)
    #expect(merged.additions == 2)
    #expect(merged.deletions == 1)
    #expect(merged.patch.contains("+y"))
    #expect(merged.patch.contains("+z"))
  }

  @Test("the mapper fires onFileChange for a successful edit tool")
  func mapperEmitsFileChange() {
    let collector = DiffCollector()
    var mapper = PiStreamMapper()
    mapper.onFileChange = { collector.add($0) }

    let lines = [
      #"{"type":"message_start","message":{"role":"assistant","model":"m"}}"#,
      #"{"type":"tool_execution_start","toolCallId":"c1","toolName":"edit","args":{"filePath":"src/a.swift","oldText":"a","newText":"b"}}"#,
      #"{"type":"tool_execution_end","toolCallId":"c1","toolName":"edit","result":{"content":[{"type":"text","text":"ok"}]},"isError":false}"#,
      #"{"type":"agent_settled"}"#,
    ]
    for line in lines { _ = mapper.map(line) }

    #expect(collector.diffs.count == 1)
    #expect(collector.diffs.first?.file == "src/a.swift")
  }

  @Test("a failed tool fires no file change")
  func mapperSkipsFailedTool() {
    let collector = DiffCollector()
    var mapper = PiStreamMapper()
    mapper.onFileChange = { collector.add($0) }

    let lines = [
      #"{"type":"message_start","message":{"role":"assistant","model":"m"}}"#,
      #"{"type":"tool_execution_start","toolCallId":"c1","toolName":"edit","args":{"filePath":"a","oldText":"a","newText":"b"}}"#,
      #"{"type":"tool_execution_end","toolCallId":"c1","toolName":"edit","isError":true}"#,
      #"{"type":"agent_settled"}"#,
    ]
    for line in lines { _ = mapper.map(line) }

    #expect(collector.diffs.isEmpty)
  }
}
