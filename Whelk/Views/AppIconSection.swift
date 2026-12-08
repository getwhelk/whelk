import SwiftUI
import WhelkKit
import WidgetKit

enum AppIconChoice: String, CaseIterable, Identifiable {
  case mark
  case tuck

  var id: String { rawValue }

  var kind: AppIconKind { AppIconKind(rawValue: rawValue) ?? .mark }

  var alternateIconName: String? {
    switch self {
    case .mark: nil
    case .tuck: "Tuck"
    }
  }

  init(alternateIconName: String?) {
    self = Self.allCases.first { $0.alternateIconName == alternateIconName } ?? .mark
  }

  var label: String {
    switch self {
    case .mark: String(localized: "The mark", comment: "The default app icon choice.")
    case .tuck: String(localized: "Tuck", comment: "The alternate app icon choice, the mascot.")
    }
  }
}

enum AppIconSwitch {
  #if os(iOS)
    static let offered = true
  #else
    static let offered = false
  #endif

  static let footnote = String(
    localized:
      "The mark is the default. Tuck replaces it on the home screen, and the system confirms the change.",
    comment: "Footnote under the app icon choice on iPhone and iPad."
  )

  static let unavailable = String(
    localized:
      "macOS changes the Dock icon only while Whelk runs and Finder keeps the mark, so Tuck is offered on iPhone and iPad only.",
    comment: "Explains why the Mac app does not offer the Tuck app icon."
  )
}

struct AppIconSection: View {
  @State private var current = AppIconChoice.mark
  @State private var failure: String?

  var body: some View {
    Section {
      ForEach(AppIconChoice.allCases) { choice in
        Button {
          choose(choice)
        } label: {
          HStack(spacing: 12) {
            appIconThumbnail(choice)
            Text(choice.label)
            Spacer()
            if choice == current, AppIconSwitch.offered {
              Image(systemName: "checkmark")
                .accessibilityHidden(true)
            }
          }
        }
        .disabled(!AppIconSwitch.offered)
        .accessibilityAddTraits(choice == current && AppIconSwitch.offered ? .isSelected : [])
        .accessibilityIdentifier("app-icon-\(choice.rawValue)")
      }
    } header: {
      ledgerSectionHeader(
        "App Icon",
        help: LocalizedStringKey(
          failure ?? (AppIconSwitch.offered ? AppIconSwitch.footnote : AppIconSwitch.unavailable)))
    }
    .task {
      current = Self.installed
      persist(current)
    }
  }

  private func persist(_ choice: AppIconChoice) {
    AppIconPreference.set(choice.kind)
    WidgetCenter.shared.reloadAllTimelines()
  }

  @ViewBuilder private func appIconThumbnail(_ choice: AppIconChoice) -> some View {
    ZStack {
      RoundedRectangle(cornerRadius: 10, style: .continuous)
        .fill(WhelkColor.background)
      RoundedRectangle(cornerRadius: 10, style: .continuous)
        .strokeBorder(WhelkColor.hairline, lineWidth: 1)
      switch choice {
      case .mark:
        WhelkMark(size: 28)
      case .tuck:
        Image("TuckIcon")
          .resizable()
          .scaledToFit()
          .padding(6)
      }
    }
    .frame(width: 44, height: 44)
    .accessibilityHidden(true)
  }

  private static var installed: AppIconChoice {
    #if os(iOS)
      AppIconChoice(alternateIconName: UIApplication.shared.alternateIconName)
    #else
      .mark
    #endif
  }

  private func choose(_ choice: AppIconChoice) {
    #if os(iOS)
      guard choice != current, UIApplication.shared.supportsAlternateIcons else { return }
      Task {
        do {
          try await UIApplication.shared.setAlternateIconName(choice.alternateIconName)
          current = Self.installed
          persist(current)
          failure = nil
        } catch {
          failure = String(
            localized:
              "The system refused the icon change, so the home screen keeps the icon it had. Choose it again to retry.",
            comment: "Shown when iOS refuses to change the app icon.")
        }
      }
    #endif
  }
}
