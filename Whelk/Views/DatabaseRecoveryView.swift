import SwiftUI
import WhelkKit

struct DatabaseRecoveryView: View {
  let failure: AppEnvironment.DatabaseOpenFailure
  let retry: () -> Void
  let reset: () -> Void

  @State private var showingDetail = false
  @State private var confirmingReset = false

  var body: some View {
    VStack(alignment: .leading, spacing: 20) {
      Text("The record could not be opened")
        .font(WhelkFont.display(28))
        .foregroundStyle(WhelkColor.foreground)

      Text(
        "Whelk keeps your conversations in one encrypted file on this device. It is there, and this launch could not read it. Nothing has been deleted."
      )
      .foregroundStyle(WhelkColor.foreground)

      Text(
        failure.reason
          ?? String(
            localized:
              "This usually means the device is out of storage, or the key that unlocks the file is no longer in the keychain, which happens after some restores. Free some space and try again first.",
            comment:
              "Fallback advice on the recovery screen when the failure has no recognized reason."
          )
      )
      .foregroundStyle(WhelkColor.foreground)

      if let path = failure.path {
        LabeledContent("File") {
          Text(path)
            .font(WhelkFont.data(12))
            .foregroundStyle(WhelkColor.secondary)
            .textSelection(.enabled)
        }
      }

      DisclosureGroup("What the system reported", isExpanded: $showingDetail) {
        Text(failure.underlying)
          .font(WhelkFont.data(12))
          .foregroundStyle(WhelkColor.secondary)
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      .accessibilityIdentifier("database-failure-detail")

      Spacer()

      Button(action: retry) {
        Text("Try again")
          .frame(maxWidth: .infinity)
      }
      .ledgerProminentButton()
      .accessibilityIdentifier("database-retry-button")

      if failure.offersNewRecord {
        Button(role: .destructive) {
          confirmingReset = true
        } label: {
          Text("Start a new record")
            .frame(maxWidth: .infinity)
        }
        .accessibilityIdentifier("database-reset-button")

        Text(
          "Starting a new record deletes every conversation on this device. Servers and settings are kept. There is no undo here. If sync was on, your other devices and your server still hold their copies."
        )
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.foreground)
      }
    }
    .padding(24)
    .frame(maxWidth: 520)
    .background(WhelkColor.background)
    .confirmationDialog(
      "Delete every conversation on this device?",
      isPresented: $confirmingReset,
      titleVisibility: .visible
    ) {
      Button("Delete and start over", role: .destructive, action: reset)
      Button("Cancel", role: .cancel) {}
    } message: {
      Text(
        "This cannot be undone on this device. If sync was on, your other devices and your server still hold their copies."
      )
    }
  }
}
