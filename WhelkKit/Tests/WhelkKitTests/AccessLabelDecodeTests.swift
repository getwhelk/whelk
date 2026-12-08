import Foundation
import Testing

@testable import WhelkKit

@Suite("Access labels decode leniently")
struct AccessLabelDecodeTests {
  private static func cases() throws -> [[String: Any]] {
    let url = try #require(
      Bundle.module.url(
        forResource: "access-checks", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared access-check fixture"
    )
    let root = try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    return try #require(root["decode"] as? [[String: Any]])
  }

  private static func events(carrying access: Any) -> [[String: Any]] {
    [
      ["type": "message_start", "message_id": "m", "role": "assistant", "access": access],
      [
        "type": "tool_call_start", "tool_call_id": "t", "message_id": "m", "name": "n",
        "access": access,
      ],
      [
        "type": "context_snapshot", "message_id": "m", "mention": "docs/", "text": "", "files": [],
        "access": access,
      ],
    ]
  }

  private static func access(of event: SessionEvent) -> AccessLabel? {
    switch event {
    case .messageStart(let start): start.access
    case .toolCallStart(let start): start.access
    case .contextSnapshot(let snapshot): snapshot.access
    default: nil
    }
  }

  @Test("every side reads the same label, or none, from the same bytes")
  func sharedDecodeCases() throws {
    let cases = try Self.cases()
    #expect(cases.count == 14)
    for item in cases {
      let name = item["name"] as? String ?? "?"
      let expected = (item["expect"] as? [String: Any]).map {
        AccessLabel(label: $0["label"] as! String, rank: ($0["rank"] as! NSNumber).uint32Value)
      }
      for event in Self.events(carrying: item["access"] ?? NSNull()) {
        let data = try JSONSerialization.data(withJSONObject: event)
        let decoded = try JSONDecoder().decode(SessionEvent.self, from: data)
        if case .unrecognized = decoded { Issue.record("\(name) lost its event") }
        #expect(Self.access(of: decoded) == expected, "\(name) in \(decoded.typeTag)")
      }
    }
  }

  @Test("a label survives a round trip, and no label writes no key")
  func roundTrip() throws {
    let labeled = SessionEvent.messageStart(
      MessageStart(
        messageID: MessageID("m"), role: .assistant, access: AccessLabel(label: "team", rank: 1)))
    let again = try JSONDecoder().decode(
      SessionEvent.self, from: try JSONEncoder().encode(labeled))
    #expect(again == labeled)
    let bare = try JSONEncoder().encode(
      SessionEvent.messageStart(MessageStart(messageID: MessageID("m"), role: .assistant)))
    #expect(String(decoding: bare, as: UTF8.self).contains("access") == false)
  }
}
