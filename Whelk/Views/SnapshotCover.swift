import SwiftUI

struct SnapshotCover: View {
  var body: some View {
    ZStack {
      WhelkColor.background
      VStack(spacing: 12) {
        LogoMark(size: 64)
        Rectangle()
          .fill(WhelkColor.accent)
          .frame(width: 64, height: 1)
      }
    }
    .ignoresSafeArea()
    .accessibilityHidden(true)
  }
}
