import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("The whelk:// route table through the core")
struct WhelkLinkParityTests {
  private struct Fixture: Decodable {
    struct Case: Decodable {
      var url: String
      var route: String?
      var text: String?
      var id: String?
      var section: String?
    }

    var sections: [String]
    var cases: [Case]
  }

  private func fixture() throws -> Fixture {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/links.json")
    return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
  }

  private func described(_ link: WhelkLink?) -> Fixture.Case? {
    switch link {
    case nil:
      nil
    case .newChat(let text):
      Fixture.Case(url: "", route: "new", text: text)
    case .conversation(let id):
      Fixture.Case(url: "", route: "conversation", id: id)
    case .settings(let section):
      Fixture.Case(
        url: "", route: "settings", section: section.map { linkSettingsSectionName(section: $0) })
    }
  }

  @Test("every case parses to the route the fixture names")
  func everyCaseParses() throws {
    let fixture = try fixture()
    #expect(fixture.cases.count == 35)
    for expected in fixture.cases {
      let got = described(parseWhelkLink(url: expected.url))
      #expect(got?.route == expected.route, "\(expected.url)")
      #expect(got?.text == expected.text, "\(expected.url)")
      #expect(got?.id == expected.id, "\(expected.url)")
      #expect(got?.section == expected.section, "\(expected.url)")
    }
  }

  @Test("the Settings sections are the core's table")
  func sectionsMatch() throws {
    let names = [LinkSettingsSection.server, .appearance, .sync, .privacy]
      .map { linkSettingsSectionName(section: $0) }
    #expect(names == (try fixture().sections))
  }
}
