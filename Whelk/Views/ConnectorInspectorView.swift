import SwiftUI
import WhelkKit

struct ConnectorInspectorView: View {
  let transcript: TranscriptState

  @State private var selected: ToolCallID?

  private var groups: [ConnectorInspection.Group] {
    ConnectorInspection.groups(for: transcript)
  }

  var body: some View {
    Group {
      if groups.isEmpty {
        empty
      } else {
        content
      }
    }
    .navigationTitle("Connector Inspector")
  }

  private var empty: some View {
    VStack(spacing: 8) {
      Text("No tool calls yet")
        .font(WhelkFont.ui(17))
        .foregroundStyle(WhelkColor.foreground)
      Text("Once a turn calls a connector, its requests and responses appear here.")
        .font(WhelkFont.ui(13))
        .foregroundStyle(WhelkColor.foreground)
        .multilineTextAlignment(.center)
    }
    .frame(maxWidth: 340)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(WhelkColor.background)
  }

  private var content: some View {
    HStack(spacing: 0) {
      callList
        .frame(maxHeight: .infinity)
      Rectangle()
        .fill(WhelkColor.hairlineEmphasis)
        .frame(width: 1)
      detail
    }
    .background(WhelkColor.background)
  }

  private var callList: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(groups) { group in
          GroupHeader(group: group)
          ForEach(group.calls) { call in
            CallRow(call: call, isSelected: selected == call.id)
              .onTapGesture { selected = call.id }
              .accessibilityAddTraits(selected == call.id ? [.isButton, .isSelected] : .isButton)
          }
        }
      }
      .padding(.vertical, 8)
    }
    .frame(width: 280)
    .background(WhelkColor.surface)
  }

  @ViewBuilder
  private var detail: some View {
    if let call = groups.flatMap(\.calls).first(where: { $0.id == selected }) {
      CallDetail(call: call)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    } else {
      Text("Select a tool call")
        .font(WhelkFont.ui(13))
        .foregroundStyle(WhelkColor.secondary)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }
}

private struct GroupHeader: View {
  let group: ConnectorInspection.Group

  var body: some View {
    HStack(spacing: 6) {
      Text(
        group.connectorID?.uppercased()
          ?? String(
            localized: "LOCAL TOOLS",
            comment:
              "Inspector section for tool calls that ran on the user's own machine rather than through a connector."
          )
      )
      .font(WhelkFont.data(10))
      .tracking(1.4)
      .foregroundStyle(WhelkColor.secondary)
      if group.badged {
        Image(systemName: "arrow.up.forward.square")
          .font(WhelkFont.ui(9))
          .foregroundStyle(WhelkColor.accent)
          .accessibilityLabel("Leaves your network")
      }
      Spacer()
    }
    .padding(.horizontal, 14)
    .padding(.top, 14)
    .padding(.bottom, 6)
  }
}

private struct CallRow: View {
  let call: ConnectorInspection.Call
  let isSelected: Bool

  var body: some View {
    HStack(alignment: .top, spacing: 8) {
      StatusDot(status: call.status)
        .padding(.top, 2)
      VStack(alignment: .leading, spacing: 2) {
        Text(call.name)
          .font(WhelkFont.data(12))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(1)
          .truncationMode(.middle)
        if !call.argumentPreview.isEmpty {
          Text(call.argumentPreview)
            .font(WhelkFont.data(11))
            .foregroundStyle(WhelkColor.secondary)
            .lineLimit(1)
            .truncationMode(.tail)
        }
      }
      Spacer(minLength: 0)
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 7)
    .background(alignment: .leading) {
      ZStack(alignment: .leading) {
        isSelected ? WhelkColor.background : WhelkColor.surface
        if isSelected {
          Rectangle().fill(WhelkColor.accent).frame(width: 2)
        }
      }
    }
    .contentShape(Rectangle())
  }
}

private struct StatusDot: View {
  let status: ToolCallStatus?

  var body: some View {
    Image(systemName: symbol)
      .font(WhelkFont.ui(9))
      .foregroundStyle(color)
      .accessibilityLabel(label)
  }

  private var symbol: String {
    switch status {
    case .completed: "checkmark.circle.fill"
    case .failed: "exclamationmark.octagon.fill"
    case .cancelled, .unknown: "stop.circle"
    case .none: "circle.dotted"
    }
  }

  private var label: String {
    switch status {
    case .completed:
      String(localized: "done", comment: "A connector call that finished, in the inspector list.")
    case .failed:
      String(localized: "failed", comment: "A connector call that failed, in the inspector list.")
    case .cancelled, .unknown:
      String(
        localized: "stopped", comment: "A connector call that stopped, in the inspector list.")
    case .none:
      String(
        localized: "in flight",
        comment: "A connector call with no answer yet, in the inspector list."
      )
    }
  }

  private var color: Color {
    switch status {
    case .completed: WhelkColor.success
    case .failed: WhelkColor.danger
    case .cancelled, .unknown, .none: WhelkColor.inFlight
    }
  }
}

private struct CallDetail: View {
  let call: ConnectorInspection.Call

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 18) {
        Text(call.name)
          .font(WhelkFont.data(15))
          .foregroundStyle(WhelkColor.foreground)
          .textSelection(.enabled)

        Payload(
          title: String(
            localized: "REQUEST",
            comment: "Inspector heading above the arguments a model sent to a tool."),
          text: call.arguments
        )
        Payload(
          title: String(
            localized: "RESPONSE", comment: "Inspector heading above what a tool returned."),
          text: call.result ?? ""
        )
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(20)
    }
  }
}

private struct Payload: View {
  let title: String
  let text: String

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(title)
        .font(WhelkFont.data(10))
        .tracking(1.4)
        .foregroundStyle(WhelkColor.secondary)
      Text(text.isEmpty ? "(empty)" : text)
        .font(WhelkFont.data(12))
        .foregroundStyle(text.isEmpty ? WhelkColor.secondary : WhelkColor.foreground)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(WhelkColor.surface)
        .overlay(Rectangle().stroke(WhelkColor.hairlineEmphasis, lineWidth: 1))
    }
  }
}
