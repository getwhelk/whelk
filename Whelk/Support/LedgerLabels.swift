import SwiftUI
import WhelkKit

extension WhelkColor {
  static var danger: Color { Color(light: 0xB3261E, dark: 0xF08A7E) }

  static var success: Color { Color(light: 0x17726B, dark: 0x4FB3A8) }

  static var inFlight: Color { secondary }

  static var caution: Color { accent }
}

extension View {
  func ledgerCard() -> some View {
    background(WhelkColor.surface)
      .overlay(Rectangle().strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1))
  }

  func ledgerProminentButton() -> some View {
    buttonStyle(.borderedProminent)
      .tint(WhelkColor.accent)
      .foregroundStyle(WhelkColor.accentText)
      .buttonBorderShape(.roundedRectangle(radius: 2))
  }
}

struct LedgerToggleStyle: ToggleStyle {
  func makeBody(configuration: Configuration) -> some View {
    Toggle(configuration)
      .toggleStyle(.automatic)
      .tint(WhelkColor.seal)
  }
}

extension ToggleStyle where Self == LedgerToggleStyle {
  static var ledger: LedgerToggleStyle { LedgerToggleStyle() }
}

extension View {
  func ledgerSheet<Content: View>(
    isPresented: Binding<Bool>,
    onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping () -> Content
  ) -> some View {
    sheet(isPresented: isPresented, onDismiss: onDismiss) {
      content().toggleStyle(.ledger)
    }
  }

  func ledgerSheet<Item: Identifiable, Content: View>(
    item: Binding<Item?>,
    onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping (Item) -> Content
  ) -> some View {
    sheet(item: item, onDismiss: onDismiss) { presented in
      content(presented).toggleStyle(.ledger)
    }
  }

  func ledgerPopover<Content: View>(
    isPresented: Binding<Bool>,
    @ViewBuilder content: @escaping () -> Content
  ) -> some View {
    popover(isPresented: isPresented) {
      content()
        .toggleStyle(.ledger)
        .presentationCompactAdaptation(.popover)
    }
  }
}

enum HitRegion {
  static let inset: CGFloat = 16
}

extension View {
  func expandedHitRegion(_ edges: Edge.Set = .vertical) -> some View {
    padding(edges, HitRegion.inset)
      .contentShape(Rectangle())
  }

  func collapsedHitRegionLayout(_ edges: Edge.Set = .vertical) -> some View {
    padding(edges, -HitRegion.inset)
  }
}

extension View {
  func ledgerSectionLabel() -> some View {
    font(WhelkFont.data(10))
      .textCase(.uppercase)
      .tracking(1.4)
      .foregroundStyle(WhelkColor.secondary)
  }

  func ledgerData(_ size: CGFloat = 12) -> some View {
    font(WhelkFont.data(size))
      .tracking(size * 0.06)
      .foregroundStyle(WhelkColor.secondary)
      .environment(\.layoutDirection, .leftToRight)
  }
}

func connectorTierLabel(_ tier: String) -> String? {
  switch tier {
  case "unsigned":
    return String(
      localized: "connector.tier.unsigned", defaultValue: "Unsigned",
      comment: "Badge for an unsigned plugin connector")
  case "community":
    return String(
      localized: "connector.tier.community", defaultValue: "Community",
      comment: "Badge for a community-signed plugin connector")
  case "verified":
    return String(
      localized: "connector.tier.verified", defaultValue: "Verified",
      comment: "Badge for a Whelk-verified plugin connector")
  default:
    return nil
  }
}

struct ReversibilityBadge: View {
  let label: String

  var body: some View {
    SwiftUI.Text(label)
      .font(WhelkFont.text(.caption2))
      .foregroundStyle(WhelkColor.secondary)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .overlay(Rectangle().strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1))
  }
}

struct ApprovalAnchorCard: View {
  let anchor: ApprovalAnchor

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      SwiftUI.Text(anchor.summary)
        .font(WhelkFont.text(.footnote).bold())
        .foregroundStyle(WhelkColor.foreground)
      ForEach(anchor.fields ?? [], id: \.label) { field in
        HStack(alignment: .firstTextBaseline, spacing: 6) {
          SwiftUI.Text(field.label)
            .font(WhelkFont.text(.caption))
            .foregroundStyle(WhelkColor.secondary)
          SwiftUI.Text(field.value).ledgerData().textSelection(.enabled)
        }
      }
      if let body = anchor.body, !body.isEmpty {
        SwiftUI.Text(body).ledgerData().textSelection(.enabled)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(10)
    .ledgerCard()
    .accessibilityElement(children: .combine)
  }
}

struct PermissionOptionLabel: View {
  let option: PermissionOption
  let primary: Bool

  var body: some View {
    SwiftUI.Text(option.label)
      .font(WhelkFont.text(.footnote).bold())
      .frame(maxWidth: .infinity)
      .lineLimit(1)
      .minimumScaleFactor(0.85)
      .padding(.vertical, 8)
      .foregroundStyle(option.kind == .deny ? WhelkColor.danger : WhelkColor.foreground)
      .overlay(
        Rectangle().strokeBorder(
          permissionOptionBorder(option, primary: primary), lineWidth: primary ? 2 : 1)
      )
      .contentShape(Rectangle())
  }
}
