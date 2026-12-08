import SwiftUI
import Testing

@testable import Whelk

@MainActor
struct LedgerContrastTests {

  private func resolved(_ color: Color, _ scheme: ColorScheme) -> Color.Resolved {
    var environment = EnvironmentValues()
    environment.colorScheme = scheme
    return color.resolve(in: environment)
  }

  private func luminance(_ c: Color.Resolved) -> Double {
    func channel(_ v: Float) -> Double {
      let c = Double(v)
      return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
    }
    return 0.2126 * channel(c.red) + 0.7152 * channel(c.green) + 0.0722 * channel(c.blue)
  }

  private func ratio(_ a: Color.Resolved, _ b: Color.Resolved) -> Double {
    let la = luminance(a)
    let lb = luminance(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)
  }

  private func over(_ foreground: Color.Resolved, _ background: Color.Resolved) -> Color.Resolved {
    let a = foreground.opacity
    return Color.Resolved(
      red: foreground.red * a + background.red * (1 - a),
      green: foreground.green * a + background.green * (1 - a),
      blue: foreground.blue * a + background.blue * (1 - a)
    )
  }

  private let schemes: [(name: String, scheme: ColorScheme)] = [
    ("light", .light), ("dark", .dark),
  ]

  @Test("an emphasis hairline is a visible boundary on both fills")
  func emphasisHairlineIsVisible() {
    for (name, scheme) in schemes {
      for (fillName, fill) in [
        ("background", WhelkColor.background), ("surface", WhelkColor.surface),
      ] {
        let base = resolved(fill, scheme)
        let measured = ratio(over(resolved(WhelkColor.hairlineEmphasis, scheme), base), base)
        #expect(measured >= 3.0, "the \(name) emphasis hairline on \(fillName) is \(measured):1")
      }
    }
  }

  @Test("the user bubble stands out from the page in both appearances")
  func userBubbleEdge() {
    for (name, scheme) in schemes {
      let measured = ratio(
        resolved(WhelkColor.seal, scheme), resolved(WhelkColor.background, scheme))
      #expect(measured >= 3.0, "the \(name) user bubble on the page is \(measured):1")
    }
  }

  @Test("an accent text link is readable on both fills")
  func accentIsReadable() {
    for (name, scheme) in schemes {
      let accent = resolved(WhelkColor.accent, scheme)
      for (fillName, fill) in [
        ("background", WhelkColor.background), ("surface", WhelkColor.surface),
      ] {
        let measured = ratio(accent, resolved(fill, scheme))
        #expect(measured >= 4.5, "the \(name) accent on \(fillName) is \(measured):1")
      }
    }
  }

  @Test("the label on the one accent-filled control is readable")
  func accentLabelIsReadable() {
    for (name, scheme) in schemes {
      let measured = ratio(
        resolved(WhelkColor.accentText, scheme), resolved(WhelkColor.accent, scheme)
      )
      #expect(measured >= 4.5, "the \(name) accent label is \(measured):1")
    }
  }

  @Test("body text is readable on both fills")
  func bodyTextIsReadable() {
    for (name, scheme) in schemes {
      let foreground = resolved(WhelkColor.foreground, scheme)
      for (fillName, fill) in [
        ("background", WhelkColor.background), ("surface", WhelkColor.surface),
      ] {
        let measured = ratio(foreground, resolved(fill, scheme))
        #expect(measured >= 4.5, "\(name) body text on \(fillName) is \(measured):1")
      }
      let onSeal = ratio(resolved(WhelkColor.sealText, scheme), resolved(WhelkColor.seal, scheme))
      #expect(onSeal >= 4.5, "\(name) seal text is \(onSeal):1")
    }
  }

  @Test("metadata is readable on both fills")
  func secondaryIsReadable() {
    for (name, scheme) in schemes {
      let secondary = resolved(WhelkColor.secondary, scheme)
      for (fillName, fill) in [
        ("background", WhelkColor.background), ("surface", WhelkColor.surface),
      ] {
        let measured = ratio(secondary, resolved(fill, scheme))
        #expect(measured >= 4.5, "\(name) secondary on \(fillName) is \(measured):1")
      }
    }
  }

  @Test("the decorative hairline is still the quiet one")
  func decorativeHairlineStaysQuiet() {
    for (name, scheme) in schemes {
      let base = resolved(WhelkColor.background, scheme)
      let measured = ratio(over(resolved(WhelkColor.hairline, scheme), base), base)
      #expect(
        measured < 2.0, "the \(name) decorative hairline is \(measured):1, no longer decorative")
    }
  }
}
