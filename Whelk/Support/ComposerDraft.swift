import Observation
import SwiftUI
import WhelkKit

@MainActor
@Observable
final class ComposerDraft {
  var text: String = ""
  var selection: TextSelection?
  var attachments: [MessageAttachment] = []
  var isAtEnd: Bool = true

  func clear() {
    text = ""
    selection = nil
    attachments = []
  }
}
