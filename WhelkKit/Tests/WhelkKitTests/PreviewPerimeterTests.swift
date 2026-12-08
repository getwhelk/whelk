import Foundation
import Testing

@testable import WhelkKit

@Suite("Preview perimeter")
struct PreviewPerimeterTests {
  private func rules(for host: String) throws -> [[String: Any]] {
    let raw = PreviewPerimeter.blockEverythingExcept(host)
    return try #require(
      try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [[String: Any]]
    )
  }

  @Test("it blocks by the resource's own URL, not the page's domain")
  func matchesTheResource() throws {
    let parsed = try rules(for: "mac-studio.local")
    for rule in parsed {
      let trigger = try #require(rule["trigger"] as? [String: Any])
      #expect(trigger["unless-domain"] == nil)
      #expect(trigger["if-domain"] == nil)
      #expect(trigger["url-filter"] != nil)
    }
  }

  @Test("block first, then exempt the server, in that order")
  func orderIsTheDesign() throws {
    let parsed = try rules(for: "mac-studio.local")
    #expect(parsed.count == 2)
    #expect((parsed[0]["trigger"] as? [String: Any])?["url-filter"] as? String == ".*")
    #expect((parsed[0]["action"] as? [String: Any])?["type"] as? String == "block")
    #expect((parsed[1]["action"] as? [String: Any])?["type"] as? String == "ignore-previous-rules")
  }

  @Test("the exemption matches the server and its subdomains, on any port")
  func exemptionMatches() throws {
    let parsed = try rules(for: "mac-studio.local")
    let filter = try #require((parsed[1]["trigger"] as? [String: Any])?["url-filter"] as? String)
    let regex = try NSRegularExpression(pattern: filter)
    func matches(_ url: String) -> Bool {
      regex.firstMatch(in: url, range: NSRange(url.startIndex..., in: url)) != nil
    }
    #expect(matches("http://mac-studio.local:3000/index.html"))
    #expect(matches("https://mac-studio.local/app.js"))
    #expect(matches("http://dev.mac-studio.local:5173/"))
    #expect(matches("ws://mac-studio.local:5173/"))
    #expect(matches("wss://mac-studio.local:5173/hmr"))
    #expect(!matches("https://fonts.googleapis.com/css"))
    #expect(!matches("https://analytics.example.com/collect"))
    #expect(!matches("wss://analytics.example.com/socket"))
    #expect(!matches("http://mac-studio.local.evil.com/x"))
  }

  @Test("a dot in the host is a literal dot")
  func dotsAreEscaped() throws {
    let parsed = try rules(for: "mac-studio.local")
    let filter = try #require((parsed[1]["trigger"] as? [String: Any])?["url-filter"] as? String)
    let regex = try NSRegularExpression(pattern: filter)
    let impostor = "http://mac-studioXlocal/x"
    #expect(
      regex.firstMatch(in: impostor, range: NSRange(impostor.startIndex..., in: impostor)) == nil)
  }

  @Test("a hostile host cannot inject a rule or break the JSON")
  func hostIsSanitized() throws {
    for hostile in [
      #"evil"},{"trigger":{"url-filter":".*"},"action":{"type":"ignore-previous-rules"}},{"x":"#,
      #"host\"with\\escapes"#,
      "host with spaces",
      "",
    ] {
      let parsed = try rules(for: hostile)
      #expect(parsed.count == 2)
      #expect((parsed[0]["action"] as? [String: Any])?["type"] as? String == "block")
    }
  }

  @Test("the exemption is a valid regex for every host it accepts")
  func alwaysCompiles() throws {
    for host in ["mac-studio.local", "hub", "a-b.c-d.example", "192.168.1.10", ""] {
      let parsed = try rules(for: host)
      let filter = try #require((parsed[1]["trigger"] as? [String: Any])?["url-filter"] as? String)
      #expect(throws: Never.self) { try NSRegularExpression(pattern: filter) }
    }
  }
}
