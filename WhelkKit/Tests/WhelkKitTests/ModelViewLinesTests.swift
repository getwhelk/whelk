import Foundation
import Testing

@testable import WhelkKit

@Suite("Model-view note lines")
struct ModelViewLinesTests {
  @Test func anAbsentModelViewHasNoLines() {
    #expect(ModelView().lines.isEmpty)
  }

  @Test func theLinesShowEachSectionThatIsPresent() {
    let view = ModelView(
      fields: ["id", "title"],
      file: "/src/main.rs",
      redacted: [Redacted(rule: "secret", count: 2), Redacted(rule: "token", count: 1)]
    )
    #expect(
      view.lines == [
        .fields("id, title"),
        .file("/src/main.rs"),
        .redactions("secret: 2, token: 1"),
      ])
  }

  @Test func onlyThePresentSectionsAppear() {
    #expect(ModelView(file: "/a.txt").lines == [.file("/a.txt")])
  }
}
