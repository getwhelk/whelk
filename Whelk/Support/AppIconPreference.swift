import SwiftUI

enum AppIconKind: String {
  case mark
  case tuck
}

enum AppIconPreference {
  static let suiteName = "group.app.whelk.Whelk"
  private static let key = "selectedAppIcon"

  private static var shared: UserDefaults? {
    UserDefaults(suiteName: suiteName)
  }

  static func current() -> AppIconKind {
    guard let raw = shared?.string(forKey: key), let kind = AppIconKind(rawValue: raw) else {
      return .mark
    }
    return kind
  }

  static func set(_ kind: AppIconKind) {
    shared?.set(kind.rawValue, forKey: key)
  }
}

struct AppIconGlyph: View {
  var kind: AppIconKind
  var size: CGFloat

  private var cornerRadius: CGFloat { size * 0.22 }

  var body: some View {
    Group {
      switch kind {
      case .mark:
        Image("LogoTile")
          .resizable()
          .scaledToFit()
      case .tuck:
        ZStack {
          RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            .fill(WhelkColor.background)
          RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            .strokeBorder(WhelkColor.hairline, lineWidth: 1)
          Image("TuckIcon")
            .resizable()
            .scaledToFit()
            .padding(size * 0.12)
        }
      }
    }
    .frame(width: size, height: size)
    .accessibilityHidden(true)
  }
}
