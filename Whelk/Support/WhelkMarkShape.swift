import SwiftUI
import WhelkKit

struct WhelkMarkShape: Shape {
  var form: MarkForm = .full

  private static let cached: [MarkForm: [MarkPoint]] = [
    .full: markPath(form: .full),
    .medium: markPath(form: .medium),
    .reduced: markPath(form: .reduced),
  ]

  func path(in rect: CGRect) -> Path {
    let points = Self.cached[form] ?? markPath(form: form)
    guard points.count > 1 else { return Path() }
    let side = min(rect.width, rect.height)
    let originX = rect.minX + (rect.width - side) / 2
    let originY = rect.minY + (rect.height - side) / 2
    var path = Path()
    for (index, point) in points.enumerated() {
      let at = CGPoint(x: originX + point.x * side, y: originY + point.y * side)
      if index == 0 {
        path.move(to: at)
      } else {
        path.addLine(to: at)
      }
    }
    return path
  }
}

struct WhelkMark: View {
  var size: CGFloat = 72
  var form: MarkForm = .full

  var body: some View {
    WhelkMarkShape(form: form)
      .stroke(
        WhelkColor.foreground,
        style: StrokeStyle(lineWidth: max(1, size / 48), lineCap: .round, lineJoin: .round)
      )
      .frame(width: size, height: size)
      .accessibilityLabel("Whelk")
      .accessibilityAddTraits(.isImage)
  }
}
