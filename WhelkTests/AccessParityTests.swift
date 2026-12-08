import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("Access check parity with the core")
struct AccessParityTests {
  private func fixture() throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/access-checks.json")
    return try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
  }

  private func label(_ value: Any?) -> WhelkCore.AccessLabel? {
    guard let object = value as? [String: Any] else { return nil }
    return WhelkCore.AccessLabel(
      label: object["label"] as! String, rank: (object["rank"] as! NSNumber).uint32Value)
  }

  private func json(_ view: AccessView) -> NSDictionary {
    switch view {
    case .shown(let text):
      return ["shown": text]
    case .redacted(let reason, let label):
      let wire = reason == .unrecorded ? "unrecorded" : "not_cleared"
      guard let label else { return ["redacted": wire] }
      return ["redacted": wire, "label": label]
    }
  }

  @Test("the view check gives the core's answer for every shared case")
  func viewCases() throws {
    let cases = try #require(try fixture()["view"] as? [[String: Any]])
    #expect(cases.count == 11, "the shared access fixture changed; update all three suites")
    for item in cases {
      let output = try #require(item["output"] as? [String: Any])
      let view = accessView(
        output: DerivedOutput(text: output["text"] as! String, access: label(output["access"])),
        viewer: item["viewer"] as! [String]
      )
      #expect(
        json(view) == (item["expect"] as! NSDictionary), "\(item["name"] as? String ?? "?")")
    }
  }

  @Test("the combination rule gives the core's answer for every shared case")
  func highestCases() throws {
    let cases = try #require(try fixture()["highest"] as? [[String: Any]])
    for item in cases {
      let labels = (item["labels"] as! [Any]).compactMap(label)
      #expect(
        accessHighest(labels: labels) == label(item["expect"]),
        "\(item["name"] as? String ?? "?")")
    }
  }
}
