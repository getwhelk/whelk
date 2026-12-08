import SwiftUI

struct TerminalClientSection: View {
  @State private var copied = false

  var body: some View {
    Section {
      if let binary = TerminalClient.bundled {
        SwiftUI.Text(TerminalClient.linkCommand(for: binary))
          .font(WhelkFont.data(12))
          .textSelection(.enabled)
          .accessibilityIdentifier("terminal-client-command")
        Button {
          copy(TerminalClient.linkCommand(for: binary))
        } label: {
          Label(
            copied ? "Copied" : "Copy the command",
            systemImage: copied ? "checkmark" : "doc.on.doc")
        }
        .accessibilityIdentifier("terminal-client-copy-button")
      } else {
        Link(destination: SettingsView.docsURL) {
          Label("Install the terminal client", systemImage: "arrow.up.right")
        }
        .accessibilityIdentifier("terminal-client-install-link")
      }
    } header: {
      ledgerSectionHeader(
        "Terminal",
        help: LocalizedStringKey(TerminalClient.bundled == nil ? Self.separate : Self.carried))
    }
  }

  private static let carried = String(
    localized:
      "This copy of Whelk carries the terminal client. Run the command to put it on your path, and Whelk cannot do that for you: the app is sandboxed and never writes outside its own container. The terminal client keeps its own record on this Mac.",
    comment: "Explains the bundled terminal client and why the app cannot install it."
  )

  private static let separate = String(
    localized:
      "The App Store and TestFlight builds cannot carry the terminal client: the store requires every binary to be sandboxed, and a sandboxed one could not open your record. The direct download and the Homebrew cask carry it, and it runs on the same core, with its own record on this Mac.",
    comment:
      "Shown when the app bundle does not carry the terminal client, on the sandboxed store build."
  )

  private func copy(_ command: String) {
    Clipboard.copy(command)
    withAnimation {
      copied = true
    }
    Task {
      try? await Task.sleep(for: .seconds(1.5))
      withAnimation {
        copied = false
      }
    }
  }
}

enum TerminalClient {
  static var bundled: URL? {
    #if os(macOS)
      let binary = Bundle.main.bundleURL
        .appendingPathComponent("Contents/Helpers/whelk")
      return FileManager.default.isExecutableFile(atPath: binary.path) ? binary : nil
    #else
      return nil
    #endif
  }

  static func linkCommand(for binary: URL) -> String {
    let quoted = "'" + binary.path.replacingOccurrences(of: "'", with: "'\\''") + "'"
    // lint-copy: not-user-facing
    return "sudo mkdir -p /usr/local/bin && sudo ln -sf \(quoted) /usr/local/bin/whelk"
  }
}
