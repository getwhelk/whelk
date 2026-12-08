import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite("Org brain answers read the same as the core")
struct BrainParityTests {
  private func fixture() throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/brain-answers.json")
    return try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
  }

  private func calls(_ value: Any?) -> [BrainCall] {
    (value as? [[String: Any]] ?? []).map {
      BrainCall(name: $0["name"] as! String, result: $0["result"] as! String)
    }
  }

  @Test("each tool result reads as an answer or as none, as the fixture says")
  func answers() throws {
    let cases = try #require(try fixture()["answers"] as? [[String: Any]])
    #expect(cases.count == 8, "the shared brain fixture changed; update all three suites")
    for item in cases {
      let answer = brainAnswer(name: item["tool"] as! String, result: item["result"] as! String)
      let expected = item["expect"] as? [String: Any]
      #expect((answer == nil) == (expected == nil), "\(item["name"]!)")
      let ids = (expected?["facts"] as? [[String: Any]] ?? []).map { $0["id"] as! String }
      #expect(answer?.facts.map(\.id) ?? [] == ids, "\(item["name"]!)")
      #expect(
        answer?.entities.count ?? 0 == (expected?["entities"] as? [Any])?.count ?? 0,
        "\(item["name"]!)")
    }
  }

  @Test("each answer text cites the facts the fixture names, in order")
  func citations() throws {
    let cases = try #require(try fixture()["citations"] as? [[String: Any]])
    #expect(cases.count == 4, "the shared brain fixture changed; update all three suites")
    for item in cases {
      let cited = brainCitations(text: item["text"] as! String, calls: calls(item["calls"]))
      #expect(cited.map(\.id) == item["expect"] as! [String], "\(item["name"]!)")
    }
  }

  @Test("each source reads as the line the fixture gives")
  func sourceLines() throws {
    let cases = try #require(try fixture()["source_lines"] as? [[String: Any]])
    #expect(cases.count == 3, "the shared brain fixture changed; update all three suites")
    for item in cases {
      let raw = item["source"] as! [String: Any]
      let source = BrainSource(
        source: raw["source"] as! String, at: raw["at"] as? String, seat: raw["seat"] as? String,
        agent: raw["agent"] as? String, url: raw["url"] as? String)
      #expect(brainSourceLine(source: source) == item["expect"] as! String, "\(item["name"]!)")
    }
  }

  @Test("each fact's validity range reads as the fixture gives")
  func validity() throws {
    let cases = try #require(try fixture()["validity"] as? [[String: Any]])
    #expect(cases.count == 4, "the shared brain fixture changed; update all three suites")
    for item in cases {
      let got = factValidity(
        validAt: item["valid_at"] as? String, invalidAt: item["invalid_at"] as? String)
      let expected = item["expect"] as! [String: Any]
      #expect(got.current == expected["current"] as! Bool, "\(item["name"]!)")
      #expect(got.label == expected["label"] as! String, "\(item["name"]!)")
    }
  }

  @Test("an abstaining answer reads the no-answer line the fixture gives")
  func abstain() throws {
    let cases = try #require(try fixture()["abstain"] as? [[String: Any]])
    #expect(cases.count == 2, "the shared brain fixture changed; update all three suites")
    for item in cases {
      #expect(
        brainAbstainLine(reason: item["reason"] as? String) == item["expect"] as! String,
        "\(item["name"]!)")
    }
  }
}
