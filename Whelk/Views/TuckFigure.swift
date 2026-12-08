import SwiftUI
import WhelkKit

struct TuckFigure: View {
  var width: CGFloat?
  var height: CGFloat?

  init(width: CGFloat? = nil, height: CGFloat? = nil) {
    self.width = width
    self.height = height
  }

  var body: some View {
    Image("Tuck")
      .resizable()
      .scaledToFit()
      .frame(width: width, height: height)
      .accessibilityHidden(true)
  }
}

enum FirstAnswer {
  static func recorded(stored: String, finished answer: TranscriptMessage?, cloud: Bool) -> String?
  {
    firstAnswerToRecord(
      recorded: stored,
      cloud: cloud,
      answer: answer.map {
        FirstAnswerCandidate(
          messageId: $0.id.rawValue, role: $0.role.rawValue, stopReason: $0.stopReason?.rawValue,
          failed: $0.error != nil, text: $0.text)
      })
  }
}

struct FirstAnswerMark: View {
  var body: some View {
    VStack(spacing: 8) {
      TuckFigure(width: 96)
      Text("First answer, from a model you run.")
        .font(WhelkFont.text(.callout))
        .foregroundStyle(WhelkColor.foreground)
    }
    .frame(maxWidth: .infinity)
    .padding(.vertical, 8)
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("first-answer-mark")
  }
}
