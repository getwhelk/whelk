import SwiftUI

#if os(iOS)
  import UIKit
#else
  import AppKit
#endif

enum WhelkColor {
  static let background = Color(light: 0xFBF7F0, dark: 0x1A1B1E)
  static let surface = Color(light: 0xF1EFEA, dark: 0x232428)
  static let foreground = Color(light: 0x1A1B1E, dark: 0xFBF7F0)
  static let secondary = Color(light: 0x5F5D59, dark: 0xA5A39E)
  static let accent = Color(light: 0x17726B, dark: 0x4FB3A8)
  static let accentText = Color(light: 0xFBF7F0, dark: 0x1A1B1E)
  static let work = Color(light: 0xA94F28, dark: 0xDE7A47)
  static let seal = Color(light: 0x1A1B1E, dark: 0xFBF7F0)
  static let sealText = Color(light: 0xFBF7F0, dark: 0x1A1B1E)
  static let hairline = Color(light: 0xE0DDD6, dark: 0x303136)
  static let hairlineEmphasis = Color(light: 0x8A8782, dark: 0x76746F)
  static let diffAdded = Color(light: 0x17726B, dark: 0x4FB3A8)
  static let diffRemoved = Color(light: 0xB3261E, dark: 0xF08A7E)
  static let diffAddedColorblind = Color(light: 0x1D5FA8, dark: 0x7CB6F2)
  static let diffRemovedColorblind = Color(light: 0xA44A00, dark: 0xF2A15A)
  static let diffAddedHighContrast = Color(light: 0x0A5233, dark: 0x9BE8BC)
  static let diffRemovedHighContrast = Color(light: 0x8A1A12, dark: 0xFFB4A9)
}

@MainActor
enum WhelkFont {
  static var scale: CGFloat {
    #if os(macOS)
      TextScale.shared.factor
    #else
      1
    #endif
  }

  static func display(_ size: CGFloat) -> Font {
    .custom("Fraunces72pt-Light", size: size * scale, relativeTo: .largeTitle)
  }

  static func title(_ size: CGFloat) -> Font {
    .custom("Fraunces72pt-Regular", size: size * scale, relativeTo: .title3)
  }

  static func ui(_ size: CGFloat) -> Font {
    .custom("Inter", size: size * scale, relativeTo: nearestTextStyle(to: size))
  }

  static func text(_ style: Font.TextStyle) -> Font {
    let font = Font.custom("Inter", size: defaultSize(of: style) * scale, relativeTo: style)
    return style == .headline ? font.weight(.semibold) : font
  }

  static var body: Font { text(.body) }

  static func isEnlarged(_ typeSize: DynamicTypeSize) -> Bool {
    typeSize.isAccessibilitySize || scale > 1
  }

  static func system(_ style: Font.TextStyle, design: Font.Design = .default) -> Font {
    #if os(macOS)
      .system(size: defaultSize(of: style) * scale, design: design)
    #else
      .system(style, design: design)
    #endif
  }

  static func mono(_ style: Font.TextStyle) -> Font {
    system(style, design: .monospaced)
  }

  static func data(_ size: CGFloat) -> Font {
    mono(nearestTextStyle(to: size))
  }

  private static func defaultSize(of style: Font.TextStyle) -> CGFloat {
    #if os(macOS)
      let sizes: [Font.TextStyle: CGFloat] = [
        .largeTitle: 26, .title: 22, .title2: 17, .title3: 15, .headline: 13, .body: 13,
        .callout: 12, .subheadline: 11, .footnote: 10, .caption: 10, .caption2: 10,
      ]
    #else
      let sizes: [Font.TextStyle: CGFloat] = [
        .largeTitle: 34, .title: 28, .title2: 22, .title3: 20, .headline: 17, .body: 17,
        .callout: 16, .subheadline: 15, .footnote: 13, .caption: 12, .caption2: 11,
      ]
    #endif
    return sizes[style] ?? 17
  }

  private static func nearestTextStyle(to size: CGFloat) -> Font.TextStyle {
    let styles: [(Font.TextStyle, CGFloat)] = [
      (.caption2, 11), (.caption, 12), (.footnote, 13), (.subheadline, 15),
      (.callout, 16), (.body, 17), (.title3, 20), (.title2, 22),
      (.title, 28), (.largeTitle, 34),
    ]
    return styles.min { abs($0.1 - size) < abs($1.1 - size) }?.0 ?? .body
  }
}

struct WhelkBodyFont: ViewModifier {
  func body(content: Content) -> some View {
    content.font(WhelkFont.body)
  }
}

struct EnlargedLineLimit: ViewModifier {
  let lines: Int
  @Environment(\.dynamicTypeSize) private var typeSize

  func body(content: Content) -> some View {
    content.lineLimit(WhelkFont.isEnlarged(typeSize) ? lines * 4 : lines)
  }
}

extension View {
  func lineLimit(enlargedFrom lines: Int) -> some View {
    modifier(EnlargedLineLimit(lines: lines))
  }
}

#if os(macOS)
  @MainActor
  @Observable
  final class TextScale {
    static let shared = TextScale()
    static let steps: [CGFloat] = [1, 1.25, 1.5, 1.75, 2]

    var factor: CGFloat {
      didSet { UserDefaults.standard.set(Double(factor), forKey: SettingsKeys.textScale) }
    }

    private init() {
      let stored = CGFloat(UserDefaults.standard.double(forKey: SettingsKeys.textScale))
      factor = Self.steps.contains(stored) ? stored : 1
    }

    var canEnlarge: Bool { factor < Self.steps[Self.steps.count - 1] }
    var canReduce: Bool { factor > Self.steps[0] }
    var isActualSize: Bool { factor == 1 }

    func enlarge() { factor = Self.steps.first { $0 > factor } ?? factor }
    func reduce() { factor = Self.steps.last { $0 < factor } ?? factor }
    func reset() { factor = 1 }
  }
#endif

extension Color {
  init(hex: UInt32) {
    self.init(
      .sRGB,
      red: Double((hex >> 16) & 0xFF) / 255,
      green: Double((hex >> 8) & 0xFF) / 255,
      blue: Double(hex & 0xFF) / 255,
      opacity: 1
    )
  }

  init(light: UInt32, dark: UInt32) {
    #if os(iOS)
      self.init(
        uiColor: UIColor { trait in
          trait.userInterfaceStyle == .dark
            ? UIColor(Color(hex: dark))
            : UIColor(Color(hex: light))
        })
    #else
      self.init(
        nsColor: NSColor(name: nil) { appearance in
          let isDark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
          return NSColor(Color(hex: isDark ? dark : light))
        })
    #endif
  }
}
