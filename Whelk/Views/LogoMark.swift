import SwiftUI

struct LogoMark: View {
  var size: CGFloat

  var body: some View {
    Image("LogoTile")
      .resizable()
      .scaledToFit()
      .frame(width: size, height: size)
      .clipShape(RoundedRectangle(cornerRadius: size * 0.2237, style: .continuous))
      .accessibilityHidden(true)
  }
}
