import Foundation
import Testing

@testable import WhelkKit

@Suite("URL(userEntered:) normalization")
struct URLUserEnteredTests {

  @Test("a scheme-less host:port gets a scheme and a real host")
  func schemeLessHostPort() throws {
    let url = try #require(URL(userEntered: "mac-studio.local:4096"))
    #expect(url.scheme == "http")
    #expect(url.host() == "mac-studio.local")
    #expect(url.port == 4096)
  }

  @Test("a bare host is reachable, not a scheme")
  func bareHost() throws {
    let url = try #require(URL(userEntered: "localhost"))
    #expect(url.host() == "localhost")
    #expect(url.scheme == "http")
  }

  @Test("an explicit scheme is preserved")
  func explicitSchemePreserved() throws {
    let https = try #require(URL(userEntered: "https://box.tail1234.ts.net:8080"))
    #expect(https.scheme == "https")
    #expect(https.host() == "box.tail1234.ts.net")
    #expect(https.port == 8080)
  }

  @Test("surrounding whitespace is forgiven")
  func whitespaceTrimmed() throws {
    let url = try #require(URL(userEntered: "  http://mac.local:1234  "))
    #expect(url.host() == "mac.local")
    #expect(url.port == 1234)
  }

  @Test("nothing usable yields nil", arguments: ["", "   ", "http://", "://nope"])
  func unusableYieldsNil(_ input: String) {
    #expect(URL(userEntered: input) == nil)
  }

  @Test("the gate and the connection agree on the same input")
  func gateAndConnectionAgree() {
    for input in ["mac-studio.local:4096", "localhost:1234", "http://x.local", "   ", ""] {
      let gate = URL(userEntered: input) != nil
      let connectable = URL(userEntered: input).map { $0.host() != nil } ?? false
      #expect(gate == connectable, "disagreement on \(input.debugDescription)")
    }
  }

  @Test("a trailing slash does not make it a different server")
  func trailingSlashIsTheSameServer() throws {
    let bare = try #require(URL(userEntered: "http://hub.local:41235"))
    let slashed = try #require(URL(userEntered: "http://hub.local:41235/"))
    #expect(bare.namesSameEndpoint(as: slashed))
    #expect(slashed.namesSameEndpoint(as: bare))
  }

  @Test("scheme and host compare without regard to case")
  func schemeAndHostAreCaseInsensitive() throws {
    let lower = try #require(URL(userEntered: "http://hub.local:41235"))
    let mixed = try #require(URL(userEntered: "HTTP://Hub.Local:41235"))
    #expect(lower.namesSameEndpoint(as: mixed))
  }

  @Test("the comparison is reflexive and survives the initializer's own scheme fill")
  func aSchemelessAddressMatchesItsFilledForm() throws {
    let typed = try #require(URL(userEntered: "hub.local:41235"))
    let explicit = try #require(URL(userEntered: "http://hub.local:41235"))
    #expect(typed.namesSameEndpoint(as: explicit))
  }

  @Test("a different port, host, scheme or real path is a different server")
  func genuinelyDifferentAddressesDoNotMatch() throws {
    let base = try #require(URL(userEntered: "http://hub.local:41235"))
    let others = [
      "http://hub.local:41236",
      "http://other.local:41235",
      "https://hub.local:41235",
      "http://hub.local:41235/whelk",
    ]
    for other in others {
      let candidate = try #require(URL(userEntered: other))
      #expect(
        !base.namesSameEndpoint(as: candidate),
        "\(other) must not match the base address"
      )
    }
  }

  @Test("the slash leniency applies to a path, not only to the root")
  func aPathWithAndWithoutATrailingSlashMatches() throws {
    let bare = try #require(URL(userEntered: "http://hub.local:41235/whelk"))
    let slashed = try #require(URL(userEntered: "http://hub.local:41235/whelk/"))
    #expect(bare.namesSameEndpoint(as: slashed))
  }
}
