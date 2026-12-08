import SwiftUI
import WhelkCore

enum FlexMode {
  static let minimumHalf: CGFloat = 120

  static func composerHeight(
    container: CGSize, divisions: [CGRect], minimumHalf: CGFloat = minimumHalf
  ) -> CGFloat? {
    guard container.width > 0, container.height > 0 else { return nil }
    let fold = divisions.first {
      $0.width >= container.width * 0.8 && $0.height < container.height / 4
    }
    guard let fold else { return nil }
    let above = fold.minY
    let below = container.height - fold.maxY
    guard above >= minimumHalf, below >= minimumHalf else { return nil }
    return below
  }

  static func composerHeight(in proxy: GeometryProxy) -> CGFloat? {
    composerHeight(container: proxy.size, divisions: divisions(in: proxy))
  }

  static func paneSplit(container: CGSize, divisions: [CGRect]) -> Double? {
    divisions.lazy.compactMap { fold in
      paneSplitAtFold(
        width: container.width, height: container.height,
        fold: PaneFold(left: fold.minX, top: fold.minY, right: fold.maxX, bottom: fold.maxY),
        minimum: SessionPaneLayout.minimumWidth)
    }.first
  }

  static func paneSplit(in proxy: GeometryProxy) -> Double? {
    paneSplit(container: proxy.size, divisions: divisions(in: proxy))
  }

  private static func divisions(in proxy: GeometryProxy) -> [CGRect] {
    #if os(iOS)
      guard #available(iOS 27.1, *) else { return [] }
      return proxy.reservedRegions(kind: .division).map { $0.frame }
    #else
      return []
    #endif
  }
}
