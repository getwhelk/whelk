import Markdown
import SwiftUI
import WhelkCore

final class MarkdownRenderCache {
  private let stream = MarkdownStream()
  private var lastText: String?
  private var closedBlocks: [any BlockMarkup] = []
  private var lastBlocks: [any BlockMarkup] = []
  private(set) var parsedBytes = 0

  func blocks(for text: String) -> [any BlockMarkup] {
    if lastText == text { return lastBlocks }
    lastText = text
    let chunks = stream.advance(markdown: text)
    if chunks.reset { closedBlocks = [] }
    closedBlocks += parse(chunks.closed)
    lastBlocks = closedBlocks + parse(chunks.open)
    return lastBlocks
  }

  private func parse(_ text: String) -> [any BlockMarkup] {
    guard !text.isEmpty else { return [] }
    parsedBytes += text.utf8.count
    return SpeedSignposts.signposter.withIntervalSignpost(SpeedSignposts.markdownParse) {
      Array(Document(parsing: text).blockChildren)
    }
  }
}

final class HighlightCache {
  private var lastKey: String?
  private var lastResult = AttributedString()

  func highlighted(_ code: String, language: String?) -> AttributedString {
    let key = "\(language ?? "")\u{0}\(code)"
    if lastKey == key { return lastResult }
    lastKey = key
    lastResult = CodeHighlighter.highlight(code, language: language)
    return lastResult
  }
}
