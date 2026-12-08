import SwiftUI
import WhelkKit

struct ManagedPolicyNotice: View {
  let text: String

  init(_ text: String) {
    self.text = text
  }

  var body: some View {
    Label {
      Text(text)
        .fixedSize(horizontal: false, vertical: true)
    } icon: {
      Image(systemName: "building.2")
    }
    .font(WhelkFont.text(.footnote))
    .foregroundStyle(WhelkColor.foreground)
    .accessibilityIdentifier("managed-policy-notice")
  }
}
