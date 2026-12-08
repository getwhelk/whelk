import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Server address prefill")
struct ServerAddressPrefillTests {
  @Test("a dialect prefills localhost where a server could be listening")
  func macKeepsLocalhost() {
    let choice = ServerTypeChoice.dialect(.lmStudio)
    #expect(choice.defaultURL(localhostCanServe: true) == "http://localhost:1234")
  }

  @Test("a dialect prefills nothing where localhost cannot serve")
  func phoneGetsNoPrefill() {
    let choice = ServerTypeChoice.dialect(.lmStudio)
    #expect(choice.defaultURL(localhostCanServe: false) == nil)
  }

  @Test("no dialect prefills an address on a phone")
  func noDialectPrefillsOnAPhone() {
    for dialect in Dialect.allCases {
      let choice = ServerTypeChoice.dialect(dialect)
      #expect(
        choice.defaultURL(localhostCanServe: false) == nil,
        "\(dialect) still prefills on a phone"
      )
    }
  }

  @Test("the cloud address is prefilled on both")
  func cloudIsPrefilledEverywhere() {
    #expect(
      ServerTypeChoice.anthropic.defaultURL(localhostCanServe: true)
        == "https://api.anthropic.com"
    )
    #expect(
      ServerTypeChoice.anthropic.defaultURL(localhostCanServe: false)
        == "https://api.anthropic.com"
    )
  }

  @Test("an agent backend prefills nothing on either")
  func agentIsNeverPrefilled() {
    for kind in [ServerKind.opencode, .whelkHub] {
      let choice = ServerTypeChoice.agent(kind)
      #expect(choice.defaultURL(localhostCanServe: true) == nil)
      #expect(choice.defaultURL(localhostCanServe: false) == nil)
    }
  }

  @Test("only a Mac reports that localhost could serve")
  func theHostAnswersForItsPlatform() {
    #if os(macOS)
      #expect(ServerTypeChoice.localhostCanServe)
    #else
      #expect(!ServerTypeChoice.localhostCanServe)
    #endif
  }
}
