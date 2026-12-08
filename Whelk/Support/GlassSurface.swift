import SwiftUI

private struct GlassSurface<S: InsettableShape>: ViewModifier {
  let shape: S
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

  func body(content: Content) -> some View {
    if reduceTransparency {
      content
        .background(WhelkColor.surface, in: shape)
        .overlay(shape.strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 0.5))
    } else {
      content.glassEffect(in: shape)
    }
  }
}

extension View {
  func glassSurface(in shape: some InsettableShape) -> some View {
    modifier(GlassSurface(shape: shape))
  }
}
