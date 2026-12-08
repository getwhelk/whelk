import Foundation
import os

enum SpeedSignposts {
  static let subsystem = "app.whelk.Whelk"
  static let category = "speed"
  static let signposter = OSSignposter(subsystem: subsystem, category: category)

  static let openRecord: StaticString = "OpenRecord"
  static let openConversation: StaticString = "OpenConversation"
  static let flushToFrame: StaticString = "FlushToFrame"
  static let markdownParse: StaticString = "MarkdownParse"
}
