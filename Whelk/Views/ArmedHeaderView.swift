import SwiftUI
import WhelkKit

struct ArmedHeaderView: View {
  var host: String?
  var harness: AgentHarness?
  var workspace: String?
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var expanded = false

  private var compactLabel: String { ArmedLabel.compact(harness: harness?.rawValue) }
  private var detailLabel: String {
    ArmedLabel.summary(host: host, harness: harness?.rawValue, workspace: workspace)
  }
  private var hasDetail: Bool { detailLabel != compactLabel }

  var body: some View {
    Button {
      expanded.toggle()
    } label: {
      HStack(spacing: 6) {
        Image(systemName: "hammer.fill")
          .font(WhelkFont.text(.caption2))
          .foregroundStyle(WhelkColor.work)
        SwiftUI.Text(expanded ? detailLabel : compactLabel)
          .font(WhelkFont.text(.caption))
          .lineLimit(typeSize.isAccessibilitySize ? 4 : (expanded ? 3 : 1))
          .truncationMode(.middle)
        Spacer(minLength: 0)
        if hasDetail {
          Image(systemName: expanded ? "chevron.up" : "chevron.down")
            .font(WhelkFont.text(.caption2))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 7)
      .frame(maxWidth: .infinity, alignment: .leading)
      .glassSurface(in: RoundedRectangle(cornerRadius: 4))
      .contentShape(RoundedRectangle(cornerRadius: 4))
    }
    .buttonStyle(.plain)
    .disabled(!hasDetail)
    .padding(.horizontal, 8)
    .padding(.top, 4)
    .accessibilityLabel(expanded ? detailLabel : compactLabel)
    .accessibilityHint(
      hasDetail
        ? (expanded
          ? String(
            localized: "Hide the server address and workspace",
            comment: "VoiceOver hint on the conversation header when the address is shown.")
          : String(
            localized: "Show the server address and workspace",
            comment: "VoiceOver hint on the conversation header when the address is hidden."))
        : ""
    )
    .accessibilityIdentifier("armed-header")
  }
}

struct TailWaitView: View {
  var wait: TailWait

  var body: some View {
    SwiftUI.Text(wait.sentence)
      .font(WhelkFont.text(.caption))
      .foregroundStyle(WhelkColor.foreground)
      .fixedSize(horizontal: false, vertical: true)
      .padding(.horizontal, 12)
      .padding(.vertical, 7)
      .frame(maxWidth: .infinity, alignment: .leading)
      .glassSurface(in: RoundedRectangle(cornerRadius: 4))
      .padding(.horizontal, 8)
      .padding(.top, 4)
      .accessibilityIdentifier("tail-wait")
  }
}

struct BoundaryDivider: View {
  let boundary: TranscriptBoundary

  private var label: String {
    boundary.armed
      ? String(
        localized:
          "Using \(ArmedLabel.summary(host: boundary.host, harness: boundary.harness, workspace: boundary.workspace))",
        comment:
          "A divider in the transcript where a conversation connected to a backend. The placeholder names the host, the agent and the workspace."
      )
      : String(
        localized: "Continued as chat",
        comment: "A divider in the transcript where a conversation's backend was removed.")
  }

  var body: some View {
    HStack(spacing: 8) {
      rule
      HStack(spacing: 5) {
        Image(systemName: boundary.armed ? "hammer.fill" : "text.bubble")
          .foregroundStyle(boundary.armed ? WhelkColor.work : WhelkColor.secondary)
        SwiftUI.Text(label)
          .foregroundStyle(WhelkColor.secondary)
      }
      .font(WhelkFont.text(.caption2))
      .multilineTextAlignment(.center)
      .layoutPriority(1)
      rule
    }
    .padding(.vertical, 4)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(label)
    .accessibilityIdentifier("boundary-divider")
  }

  private var rule: some View {
    Rectangle()
      .fill(WhelkColor.hairline)
      .frame(height: 1)
  }
}

enum ArmedLabel {
  static func hostComponent(_ raw: String?) -> String? {
    guard let raw, !raw.isEmpty else { return nil }
    if let host = URL(string: raw)?.host, !host.isEmpty { return host }
    return raw
  }

  private static func harnessName(_ raw: String?) -> String? {
    switch raw {
    case "opencode": "OpenCode"
    // lint-copy: not-user-facing
    case "whelk_daemon": "Whelk Server"
    // lint-copy: not-user-facing
    case "acp_dsh": "DeepSeek Harness"
    case .some(let other) where !other.isEmpty: other
    default: nil
    }
  }

  static func components(host: String?, harness: String?, workspace: String?) -> String? {
    let workspace = (workspace?.isEmpty == false) ? workspace : nil
    let parts = [hostComponent(host), harnessName(harness), workspace].compactMap { $0 }
    return parts.isEmpty ? nil : parts.joined(separator: " · ")
  }

  static func summary(host: String?, harness: String?, workspace: String?) -> String {
    components(host: host, harness: harness, workspace: workspace)
      ?? hostComponent(host) ?? ""
  }

  static func compact(harness: String?) -> String {
    harnessName(harness)
      ?? String(
        localized: "Server",
        comment: "The compact label in a conversation header when the agent names no product.")
  }
}
