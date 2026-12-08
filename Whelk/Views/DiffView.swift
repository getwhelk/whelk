import SwiftUI
import WhelkKit

struct DiffView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  let conversationID: ConversationID
  @AppStorage(SettingsKeys.diffPalette) private var paletteWire = ""

  @State private var diffs: [FileDiff] = []
  @State private var loadFailed = false

  var body: some View {
    NavigationStack {
      Group {
        if diffs.isEmpty {
          ContentUnavailableView(
            loadFailed ? "Couldn't load changes" : "No changes",
            systemImage: loadFailed ? "exclamationmark.triangle" : "checkmark.circle",
            description: Text(
              loadFailed
                ? "Is the agent server still reachable?"
                : "The session's workspace matches its last commit.")
          )
        } else {
          List {
            ForEach(diffs) { diff in
              Section {
                PatchText(patch: diff.patch)
              } header: {
                HStack {
                  Text(diff.file)
                    .font(WhelkFont.mono(.callout))
                    .textCase(nil)
                  Spacer()
                  Text("+\(diff.additions)")
                    .foregroundStyle(diffPaletteFromWire(stored: paletteWire).added)
                  Text("−\(diff.deletions)")
                    .foregroundStyle(diffPaletteFromWire(stored: paletteWire).removed)
                }
                .font(WhelkFont.mono(.caption))
              }
            }
          }
          .listStyle(.plain)
        }
      }
      .navigationTitle("Changes")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .task {
        do {
          diffs = try await appEnvironment.fetchAgentDiff(for: conversationID)
        } catch {
          loadFailed = true
        }
      }
    }
  }
}

struct PatchText: View {
  let patch: String
  @AppStorage(SettingsKeys.diffPalette) private var paletteWire = ""

  enum Kind: Equatable {
    case header, addition, deletion, meta, context
  }

  nonisolated static func looksLikeDiff(_ text: String) -> Bool {
    WhelkCore.looksLikeDiff(text: text)
  }

  nonisolated static func classify(_ patch: String) -> [(line: String, kind: Kind)] {
    classifyPatch(patch: patch).map { line in
      let kind: Kind =
        switch line.kind {
        case .header: .header
        case .addition: .addition
        case .deletion: .deletion
        case .meta: .meta
        case .context: .context
        }
      return (line.text, kind)
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      ForEach(Array(Self.classify(patch).enumerated()), id: \.offset) { _, entry in
        Text(entry.line)
          .font(WhelkFont.mono(.caption))
          .foregroundStyle(color(for: entry.kind))
          .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .textSelection(.enabled)
    .environment(\.layoutDirection, .leftToRight)
    .accessibilityElement(children: .combine)
  }

  private func color(for kind: Kind) -> Color {
    let palette = diffPaletteFromWire(stored: paletteWire)
    return switch kind {
    case .header, .meta: WhelkColor.secondary
    case .addition: palette.added
    case .deletion: palette.removed
    case .context: WhelkColor.foreground
    }
  }

}

extension DiffPalette {
  static let choices: [DiffPalette] = [.default, .colorblind, .highContrast]

  var added: Color {
    switch self {
    case .default: WhelkColor.diffAdded
    case .colorblind: WhelkColor.diffAddedColorblind
    case .highContrast: WhelkColor.diffAddedHighContrast
    }
  }

  var removed: Color {
    switch self {
    case .default: WhelkColor.diffRemoved
    case .colorblind: WhelkColor.diffRemovedColorblind
    case .highContrast: WhelkColor.diffRemovedHighContrast
    }
  }

  var label: String {
    switch self {
    case .default:
      String(localized: "Default", comment: "Diff colors: green for added lines, red for removed.")
    case .colorblind:
      String(
        localized: "Colorblind: blue and orange",
        comment: "Diff colors: blue for added lines, orange for removed.")
    case .highContrast:
      String(
        localized: "High contrast", comment: "Diff colors: darker or brighter green and red.")
    }
  }
}
