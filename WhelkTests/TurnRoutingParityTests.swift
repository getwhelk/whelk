import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("Turn routing wire fixtures")
struct TurnRoutingParityTests {
  private struct Row: Decodable {
    let id: String
    let kind: String
    let models: [String]
    let `default`: String?

    var server: RosterServer {
      RosterServer(id: id, kind: kind, modelIds: models, defaultModel: `default`)
    }
  }

  private struct RoutingCase: Decodable {
    let `case`: String
    let preference: String
    let automatic: Bool
    let text: String
    let task: String
    let rules_json: String
    let rule_count: Int
    let roster: [Row]
    let server_id: String?
    let model: String?
    let last_used_model: String?
    let on_device_model: String?
    let availability: String
    let run: String?
    let run_model: String?
    let moved_because: String?
    let refuse: String?
  }

  private struct ClassificationCase: Decodable {
    let `case`: String
    let text: String
    let task: String
    let confidence: String
  }

  private func cases<Case: Decodable>(_ name: String, as type: Case.Type) throws -> [Case] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/\(name)")
    return try String(contentsOf: url, encoding: .utf8)
      .split(separator: "\n")
      .map { try JSONDecoder().decode(Case.self, from: Data($0.utf8)) }
  }

  private func availability(_ value: String) -> Availability {
    switch value {
    case "available": .available
    case "not_downloaded": .notDownloaded
    case "too_long": .tooLongForThisTurn
    default: .unsupported
    }
  }

  @Test("every client routes a turn the same way")
  func everyClientRoutesATurnTheSameWay() throws {
    let all = try cases("turn-routing.jsonl", as: RoutingCase.self)
    #expect(all.count == 32, "the shared turn routing fixture changed; update all three suites")
    for item in all {
      let task = classifyTask(text: item.text).task
      #expect(routerTaskKey(task: task) == item.task, "\(item.case)")
      let rules = decodeRoutingRules(json: item.rules_json)
      #expect(rules.count == item.rule_count, "\(item.case)")
      let placement = routeTurn(
        routing: TurnRouting(
          preference: routingPreferenceFromStored(value: item.preference),
          automatic: item.automatic,
          task: task,
          rules: rules,
          roster: item.roster.map(\.server),
          serverId: item.server_id,
          model: item.model,
          lastUsedModel: item.last_used_model,
          onDeviceModel: item.on_device_model,
          onDeviceAvailability: availability(item.availability)
        )
      )
      switch placement {
      case .run(let candidate, let movedBecause):
        #expect(candidate.serverId == item.run, "\(item.case)")
        #expect(candidate.model == item.run_model, "\(item.case)")
        #expect(movedBecause.map(routingRefusalKey(refusal:)) == item.moved_because, "\(item.case)")
      case .refuse(let reason):
        #expect(routingRefusalKey(refusal: reason) == item.refuse, "\(item.case)")
      }
    }
  }

  @Test("every client classifies a draft the same way")
  func everyClientClassifiesADraftTheSameWay() throws {
    let all = try cases("task-classification.jsonl", as: ClassificationCase.self)
    #expect(
      all.count == 16, "the shared task classification fixture changed; update all three suites")
    for item in all {
      let classification = classifyTask(text: item.text)
      #expect(routerTaskKey(task: classification.task) == item.task, "\(item.case)")
      #expect(
        taskConfidenceKey(confidence: classification.confidence) == item.confidence,
        "\(item.case)")
    }
  }
}
