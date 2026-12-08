import Foundation
import Testing

@testable import Whelk

struct TerminalClientTests {
  @Test("The command links the binary the bundle actually carries")
  func linkCommandNamesTheBinary() {
    let binary = URL(fileURLWithPath: "/Applications/Whelk.app/Contents/Helpers/whelk")
    let command = TerminalClient.linkCommand(for: binary)
    #expect(command.contains(binary.path))
    #expect(command.hasSuffix("/usr/local/bin/whelk"))
  }

  @Test("A path is single-quoted, so a shell cannot read anything out of it")
  func linkCommandQuotesThePath() {
    let spaced = URL(fileURLWithPath: "/Users/a b/Whelk.app/Contents/Helpers/whelk")
    #expect(
      TerminalClient.linkCommand(for: spaced).contains(
        "'/Users/a b/Whelk.app/Contents/Helpers/whelk'"))

    let hostile = URL(fileURLWithPath: "/Users/me/$(id)/Whelk.app/Contents/Helpers/whelk")
    let command = TerminalClient.linkCommand(for: hostile)
    #expect(
      command.contains("'/Users/me/$(id)/Whelk.app/Contents/Helpers/whelk'"),
      "the person chose the folder this app sits in, and the command runs under sudo, so a substitution in the path must stay text"
    )

    let quote = URL(fileURLWithPath: "/Users/o'brien/Whelk.app/Contents/Helpers/whelk")
    #expect(
      TerminalClient.linkCommand(for: quote).contains(
        "'/Users/o'\\''brien/Whelk.app/Contents/Helpers/whelk'"))
  }

  @Test("The command creates the directory it links into")
  func linkCommandMakesTheDirectory() {
    let binary = URL(fileURLWithPath: "/Applications/Whelk.app/Contents/Helpers/whelk")
    #expect(
      TerminalClient.linkCommand(for: binary).hasPrefix("sudo mkdir -p /usr/local/bin"),
      "a Mac with no Homebrew has no /usr/local/bin, and ln would fail on the one command Settings offers"
    )
  }

  @Test("A build that carries no terminal client offers no command")
  func absentBinaryIsNotOffered() {
    #expect(
      TerminalClient.bundled == nil,
      "this test host is built without WHELK_BUNDLE_TERMINAL_CLIENT, so the section must fall back to the download link rather than name a path that is not there"
    )
  }
}
