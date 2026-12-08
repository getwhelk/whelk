import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("On-device routing wire fixture")
struct OnDeviceRoutingParityTests {
  private struct Row: Decodable {
    let server_id: String
    let model: String
    let on_device: Bool

    var candidate: RoutingCandidate {
      RoutingCandidate(serverId: server_id, model: model, onDevice: on_device)
    }
  }

  private struct Case: Decodable {
    let `case`: String
    let stay_on_device: Bool
    let selected: Row?
    let on_device: Row?
    let availability: String
    let fallback: Row?
    let run: String?
    let model: String?
    let moved_because: String?
    let refuse: String?
  }

  private func cases() throws -> [Case] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/on-device-routing.jsonl")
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

  @Test("every client places a turn the same way for each preference")
  func everyClientPlacesATurnTheSameWay() throws {
    let all = try cases()
    #expect(all.count == 10, "the shared routing fixture changed; update all three suites")
    for item in all {
      let placement = placePreferredTurn(
        selected: item.selected?.candidate,
        onDevice: item.on_device?.candidate,
        onDeviceAvailability: availability(item.availability),
        automaticFallback: item.fallback?.candidate,
        stayOnDevice: item.stay_on_device
      )
      switch placement {
      case .run(let candidate, let movedBecause):
        #expect(candidate.serverId == item.run, "\(item.case)")
        #expect(candidate.model == item.model, "\(item.case)")
        #expect(movedBecause.map(routingRefusalKey(refusal:)) == item.moved_because, "\(item.case)")
      case .refuse(let reason):
        #expect(routingRefusalKey(refusal: reason) == item.refuse, "\(item.case)")
      }
    }
  }
}
