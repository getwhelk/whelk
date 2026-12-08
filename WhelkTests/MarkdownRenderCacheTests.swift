import Markdown
import Testing

@testable import Whelk

struct MarkdownRenderCacheTests {
  private let answer = String(
    repeating: """
      The record keeps every word, and **nothing** leaves it.
      1. one

      2. two

      ```swift
      let total = 1

      print(total)
      ```

      > quoted

      - a
      - b


      """, count: 200)

  @Test func aStreamedAnswerParsesEachClosedBlockOnceAndDrawsAsAFullParse() {
    let cache = MarkdownRenderCache()
    let bytes = Array(answer.utf8)
    var reparsed = 0
    for flush in 1...200 {
      let end = bytes.count * flush / 200
      reparsed += end
      _ = cache.blocks(for: String(decoding: bytes[..<end], as: UTF8.self))
    }
    #expect(cache.parsedBytes * 20 < reparsed)
    #expect(
      cache.blocks(for: answer).map { $0.format().trimmingCharacters(in: .newlines) }
        == Document(parsing: answer).blockChildren.map {
          $0.format().trimmingCharacters(in: .newlines)
        })
  }
}
