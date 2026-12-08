import CoreGraphics
import Foundation
import Testing

@testable import Whelk

@Suite("Flex Mode parity")
struct FlexModeTests {
  private struct Case: Decodable {
    struct Chat: Decodable {
      let top: CGFloat
      let height: CGFloat
      let width: CGFloat
    }
    struct Fold: Decodable {
      let x: CGFloat
      let y: CGFloat
      let width: CGFloat
      let height: CGFloat
    }
    let name: String
    let chat: Chat
    let fold: Fold?
    let expected: CGFloat?
  }

  private func cases() throws -> [Case] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/flex/cases.json")
    return try JSONDecoder().decode([Case].self, from: Data(contentsOf: url))
  }

  @Test("every shared fold case gives the same composer height")
  func everySharedCase() throws {
    let all = try cases()
    #expect(all.count == 10, "the shared Flex Mode fixture changed; update both suites")
    for item in all {
      let divisions =
        item.fold.map {
          [CGRect(x: $0.x, y: $0.y - item.chat.top, width: $0.width, height: $0.height)]
        } ?? []
      let height = FlexMode.composerHeight(
        container: CGSize(width: item.chat.width, height: item.chat.height),
        divisions: divisions
      )
      #expect(height == item.expected, "\(item.name)")
    }
  }

  @Test("a book fold splits two sessions at the hinge, and a tabletop fold does not")
  func paneSplitAtTheFold() {
    let display = CGSize(width: 2000, height: 1400)
    let book = CGRect(x: 990, y: 0, width: 20, height: 1400)
    let tabletop = CGRect(x: 0, y: 690, width: 2000, height: 20)
    #expect(FlexMode.paneSplit(container: display, divisions: [book]) == 0.5)
    #expect(FlexMode.paneSplit(container: display, divisions: [tabletop]) == nil)
    #expect(FlexMode.paneSplit(container: display, divisions: [tabletop, book]) == 0.5)
    #expect(FlexMode.paneSplit(container: display, divisions: []) == nil)
  }
}
