import SwiftUI
import WhelkKit

struct ServerExposureNotice: View {
  let urlText: String

  private var warning: String? {
    guard let url = URL(userEntered: urlText) else { return nil }
    return ServerExposure(url: url).warning
  }

  var body: some View {
    if let warning {
      Label {
        Text(warning)
      } icon: {
        Image(systemName: "exclamationmark.shield.fill")
      }
      .font(WhelkFont.text(.footnote))
      .foregroundStyle(WhelkColor.caution)
      .accessibilityIdentifier("server-exposure-warning")
    }
  }
}
