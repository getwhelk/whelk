import SwiftUI

struct PluginBoundaryBadge: View {
  let boundary: String?

  var body: some View {
    switch boundary {
    case "local", "your_network":
      PrivateByWhelkBadge()
    case "cloud":
      CloudBoundaryBadge()
    default:
      EmptyView()
    }
  }
}

private struct CloudBoundaryBadge: View {
  var body: some View {
    HStack(spacing: 8) {
      Image(systemName: "cloud")
        .font(.system(size: 13, weight: .medium))
        .foregroundStyle(WhelkColor.foreground)
      Text(verbatim: "cloud")
        .font(WhelkFont.text(.footnote).weight(.medium))
        .foregroundStyle(WhelkColor.foreground)
    }
    .padding(.horizontal, 10)
    .padding(.vertical, 6)
    .overlay(Rectangle().stroke(WhelkColor.hairline, lineWidth: 1))
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(Text(verbatim: "cloud"))
    .accessibilityIdentifier("cloud-boundary-badge")
  }
}

struct PrivateByWhelkBadge: View {
  var body: some View {
    HStack(spacing: 8) {
      WhelkMarkShape(form: .reduced)
        .stroke(
          WhelkColor.foreground,
          style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round)
        )
        .frame(width: 16, height: 16)
      Text(verbatim: "Private by Whelk")
        .font(WhelkFont.text(.footnote).weight(.medium))
        .foregroundStyle(WhelkColor.foreground)
    }
    .padding(.horizontal, 10)
    .padding(.vertical, 6)
    .overlay(Rectangle().stroke(WhelkColor.hairline, lineWidth: 1))
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(Text(verbatim: "Private by Whelk"))
    .accessibilityIdentifier("private-by-whelk-badge")
  }
}
