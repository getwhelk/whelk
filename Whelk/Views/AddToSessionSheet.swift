import SwiftUI
import WhelkKit

enum AddToSessionAction {
  case camera
  case devices
  case photos
  case files
  case captureWindow
  case captureRegion
  case generateImage
  case meeting
  case addProject
  case permission
  case connectors
  case skills
}

struct AddToSessionSheet: View {
  @Environment(\.dismiss) private var dismiss
  @Binding var action: AddToSessionAction?
  @Binding var researchOn: Bool
  @Binding var memoryOn: Bool

  let hasAgentServer: Bool
  let isAgentConversation: Bool
  let canShowConnectors: Bool
  let canGenerateImage: Bool
  let canCaptureScreen: Bool

  private func choose(_ chosen: AddToSessionAction) {
    action = chosen
    dismiss()
  }

  var body: some View {
    NavigationStack {
      form
        #if os(macOS)
          .formStyle(.grouped)
          .frame(minWidth: 420, idealWidth: 460, minHeight: 420)
        #endif
        .navigationTitle("Add to Session")
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Cancel") { dismiss() }
          }
        }
    }
    .accessibilityIdentifier("add-to-session-sheet")
  }

  private var form: some View {
    Form {
      Section {
        row("Camera", systemImage: "camera") { choose(.camera) }
        row("Photo Library", systemImage: "photo") { choose(.photos) }
        row("Files", systemImage: "folder") { choose(.files) }
        if canCaptureScreen {
          row("Capture Active Window", systemImage: "macwindow") { choose(.captureWindow) }
          row("Capture Screen Region", systemImage: "rectangle.dashed") {
            choose(.captureRegion)
          }
        }
        if canGenerateImage {
          row("Generate Image", systemImage: "wand.and.stars") { choose(.generateImage) }
        }
        row("Record a meeting", systemImage: "record.circle") { choose(.meeting) }
      }

      Section {
        row(
          "Add a workspace…", systemImage: "folder.badge.plus",
          enabled: hasAgentServer,
          note: hasAgentServer ? nil : addServerFirst
        ) { choose(.addProject) }
        row(
          "Permission", systemImage: "lock.shield",
          enabled: hasAgentServer,
          note: hasAgentServer ? nil : addServerFirst
        ) { choose(.permission) }
        row("Devices", systemImage: "laptopcomputer.and.iphone") { choose(.devices) }
      }

      Section {
        liveToggle("Research", systemImage: "book", isOn: $researchOn, note: researchNote)
        row(
          "Connectors", systemImage: "puzzlepiece.extension",
          enabled: canShowConnectors,
          note: canShowConnectors ? nil : notAvailable
        ) { choose(.connectors) }
        row(
          "Skills", systemImage: "hammer",
          enabled: hasAgentServer,
          note: hasAgentServer ? nil : addServerFirst
        ) { choose(.skills) }
        liveToggle(
          "Memory", systemImage: "brain", isOn: $memoryOn,
          note: hasAgentServer ? memoryNote : addServerFirst, enabled: hasAgentServer)
      }
    }
  }

  private var notAvailable: String {
    String(
      localized: "Not available yet.",
      comment: "Shown under a disabled row in the add-to-session sheet.")
  }

  private var comingSoon: String {
    String(
      localized: "Coming soon",
      comment: "Shown under a feature row that is not built yet in the add-to-session sheet.")
  }

  private var addServerFirst: String {
    String(
      localized: "Add an agent server first.",
      comment: "Shown under a disabled add-to-session row when no agent server is configured.")
  }

  private var memoryNote: String {
    String(
      localized: "Let the agent use its saved memory in this session.",
      comment: "Shown under the Memory toggle in the add-to-session sheet.")
  }

  private var researchNote: String {
    String(
      localized: "Route this conversation to the research model.",
      comment: "Shown under the Research toggle in the add-to-session sheet.")
  }

  @ViewBuilder
  private func liveToggle(
    _ title: LocalizedStringKey, systemImage: String, isOn: Binding<Bool>, note: String,
    enabled: Bool = true
  ) -> some View {
    VStack(alignment: .leading, spacing: 2) {
      Toggle(isOn: isOn) {
        Label(title, systemImage: systemImage)
          .foregroundStyle(enabled ? WhelkColor.foreground : WhelkColor.secondary)
      }
      .disabled(!enabled)
      SwiftUI.Text(note)
        .font(WhelkFont.text(.caption2))
        .foregroundStyle(WhelkColor.secondary)
    }
  }

  @ViewBuilder
  private func row(
    _ title: LocalizedStringKey, systemImage: String, enabled: Bool = true, note: String? = nil,
    small: Bool = false, action: @escaping () -> Void = {}
  ) -> some View {
    Button(action: action) {
      VStack(alignment: .leading, spacing: 2) {
        Label(title, systemImage: systemImage)
          .foregroundStyle(enabled ? WhelkColor.foreground : WhelkColor.secondary)
        if let note {
          SwiftUI.Text(note)
            .font(WhelkFont.text(small ? .caption2 : .footnote))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
    }
    .buttonStyle(.plain)
    .disabled(!enabled)
  }

  @ViewBuilder
  private func disabledToggle(_ title: LocalizedStringKey, systemImage: String) -> some View {
    VStack(alignment: .leading, spacing: 2) {
      Toggle(isOn: .constant(false)) {
        Label(title, systemImage: systemImage)
          .foregroundStyle(WhelkColor.secondary)
      }
      .disabled(true)
      SwiftUI.Text(comingSoon)
        .font(WhelkFont.text(.caption2))
        .foregroundStyle(WhelkColor.secondary)
    }
  }
}
