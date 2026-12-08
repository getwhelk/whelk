import SwiftUI
import WhelkCore

struct LicensesView: View {
  @Environment(\.dismiss) private var dismiss
  private let notices = thirdPartyNotices().components(separatedBy: "\n\n")

  var body: some View {
    #if os(macOS)
      VStack(spacing: 0) {
        HStack {
          Text("Licenses").font(WhelkFont.title(20))
          Spacer()
          Button("Done") { dismiss() }
            .keyboardShortcut(.defaultAction)
        }
        .padding(16)
        Divider()
        content
      }
      .frame(minWidth: 560, idealWidth: 640, minHeight: 480, idealHeight: 640)
    #else
      NavigationStack {
        content
          .navigationTitle("Licenses")
          .inlineNavigationTitle()
          .toolbar {
            ToolbarItem(placement: .confirmationAction) {
              Button("Done") { dismiss() }
            }
          }
      }
    #endif
  }

  private var content: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 12) {
        Text(verbatim: licensingAppLicense())
        Text(verbatim: licensingPlatformLicense())
        Text(verbatim: licensingCopyright())
          .foregroundStyle(WhelkColor.secondary)
          .font(WhelkFont.text(.footnote))
        Divider()
        Text("Third-party software").ledgerSectionLabel()
        ForEach(Array(notices.enumerated()), id: \.offset) { _, paragraph in
          Text(verbatim: paragraph)
            .font(WhelkFont.text(.footnote))
            .textSelection(.enabled)
        }
      }
      .padding(16)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
    .accessibilityIdentifier("licenses-view")
  }
}
