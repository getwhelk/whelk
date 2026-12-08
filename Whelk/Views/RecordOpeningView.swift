import SwiftUI

struct RecordOpeningView: View {
  var body: some View {
    NavigationStack {
      VStack(spacing: 12) {
        ProgressView()
        Text("Opening your record.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(WhelkColor.surface)
      .navigationTitle("Whelk")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
    }
    .accessibilityIdentifier("record-opening")
  }
}

struct RecordGate<Content: View>: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @ViewBuilder let content: () -> Content

  var body: some View {
    if appEnvironment.isRecordOpen {
      content()
    } else {
      RecordOpeningView()
    }
  }
}
