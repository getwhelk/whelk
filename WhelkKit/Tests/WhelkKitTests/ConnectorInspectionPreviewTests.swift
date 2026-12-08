import Foundation
import Testing

@testable import WhelkKit

@Suite("Inspector row previews")
struct ConnectorInspectionPreviewTests {
  private func preview(_ name: String, _ arguments: String) -> String {
    ConnectorInspection.preview(name: name, arguments: arguments)
  }

  @Test("a shell call previews its command")
  func shellCommand() {
    #expect(preview("bash", #"{"command":"git status"}"#) == "git status")
    #expect(preview("local.bash", #"{"cmd":"ls -la"}"#) == "ls -la")
  }

  @Test("a file call previews its path")
  func filePath() {
    #expect(
      preview("read_file", #"{"path":"Whelk/AppEnvironment.swift"}"#)
        == "Whelk/AppEnvironment.swift")
    #expect(
      preview("write_file", #"{"command":"noop","path":"src/main.rs"}"#) == "src/main.rs"
    )
  }

  @Test("a shell call prefers its command over a path")
  func shellPrefersCommand() {
    #expect(preview("bash", #"{"path":"/tmp","command":"rm -rf build"}"#) == "rm -rf build")
  }

  @Test("anything else previews the argument the model varied")
  func genericArgument() {
    #expect(preview("notion.search", #"{"query":"tenet 1"}"#) == "tenet 1")
    #expect(preview("fetch", #"{"url":"https://example.com"}"#) == "https://example.com")
    #expect(preview("mystery.tool", #"{"whatever":"the value"}"#) == "the value")
  }

  @Test("a long command keeps its head and its tail")
  func truncation() {
    let long =
      "git log --oneline --graph --decorate --all --since=2026-01-01 -- Whelk/Views/ChatView.swift"
    let shown = preview("bash", #"{"command":"\#(long)"}"#)
    #expect(shown.count <= ConnectorInspection.previewLimit)
    #expect(shown.contains("…"))
    #expect(shown.hasPrefix("git log"))
    #expect(shown.hasSuffix("ChatView.swift"))
  }

  @Test("only the first line of a multi-line command")
  func firstLineOnly() {
    #expect(preview("bash", #"{"command":"cd android\nls"}"#) == "cd android")
  }

  @Test("a payload that does not parse previews nothing")
  func malformed() {
    #expect(preview("bash", "{\"command\":") == "")
    #expect(preview("bash", "") == "")
    #expect(preview("bash", "[1,2,3]") == "")
    #expect(preview("thing", #"{"a":"one","b":"two"}"#) == "")
  }

  @Test("a non-string argument is not previewed as one")
  func nonString() {
    #expect(preview("bash", #"{"command":123}"#) == "")
    #expect(preview("bash", #"{"command":""}"#) == "")
  }
}
