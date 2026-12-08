import SwiftUI
import WhelkKit

enum CodeHighlighter {
  static func highlight(_ code: String, language: String?) -> AttributedString {
    var result = AttributedString()
    for token in WhelkCore.highlight(code: code, languageTag: language) {
      result += styled(token.text, kind: token.kind)
    }
    return result
  }

  private static func styled(_ token: String, kind: TokenKind) -> AttributedString {
    var attributed = AttributedString(token)
    switch kind {
    case .comment:
      attributed.foregroundColor = WhelkColor.secondary
      attributed.inlinePresentationIntent = .emphasized
    case .str:
      attributed.foregroundColor = WhelkColor.success
    case .number:
      attributed.foregroundColor = WhelkColor.danger
    case .keyword:
      attributed.foregroundColor = WhelkColor.foreground.opacity(0.75)
    case .type:
      attributed.foregroundColor = WhelkColor.secondary
    case .plain:
      break
    }
    return attributed
  }
}
