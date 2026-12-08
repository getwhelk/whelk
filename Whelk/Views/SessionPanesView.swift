import SwiftUI
import WhelkCore
import WhelkKit

struct PaneChrome {
  let side: PaneSide
  let ownsAccent: Bool
  let focus: (Bool) -> Void
  let close: () -> Void

  var name: String {
    switch side {
    case .primary: "primary"
    case .beside: "beside"
    }
  }
}

enum SessionPaneLayout {
  static let minimumWidth: Double = 320
}

struct SessionPanesView<Empty: View>: View {
  @Binding var panes: SessionPanes
  @Binding var foldSplit: Double?
  let roomForTwo: Bool
  @ViewBuilder let empty: () -> Empty
  @State private var focused: PaneSide?

  var body: some View {
    let shown = sessionPanesShown(panes: panes, roomForTwo: roomForTwo).map {
      ConversationID(rawValue: $0)
    }
    Group {
      if shown.count == 2 {
        twoPanes(primary: shown[0], beside: shown[1])
      } else if let only = shown.first {
        ChatView(conversationID: only)
          .id(only)
      } else {
        empty()
      }
    }
    .onGeometryChange(for: Double?.self) { proxy in
      FlexMode.paneSplit(in: proxy)
    } action: { split in
      foldSplit = split
    }
  }

  private func twoPanes(primary: ConversationID, beside: ConversationID) -> some View {
    GeometryReader { proxy in
      let width = proxy.size.width
      HStack(spacing: 0) {
        pane(primary, side: .primary)
          .frame(width: (width * panes.split).rounded())
        PaneDivider(split: panes.split, width: width) { split in
          panes = sessionPanesResize(
            panes: panes, split: split, width: width, minimum: SessionPaneLayout.minimumWidth)
        }
        .zIndex(1)
        pane(beside, side: .beside)
          .frame(maxWidth: .infinity)
      }
    }
  }

  private func pane(_ id: ConversationID, side: PaneSide) -> some View {
    let owner = sessionPanesAccentOwner(panes: panes, focused: focused, roomForTwo: roomForTwo)
    return ChatView(
      conversationID: id,
      pane: PaneChrome(
        side: side,
        ownsAccent: owner == side,
        focus: { hasFocus in
          if hasFocus {
            focused = side
          } else if focused == side {
            focused = nil
          }
        },
        close: {
          focused = nil
          panes = sessionPanesClose(panes: panes, side: side)
        }
      )
    )
    .id(id)
  }
}

private struct PaneDivider: View {
  let split: Double
  let width: Double
  let resize: (Double) -> Void
  @State private var dragStart: Double?

  private static let handleWidth: CGFloat = 12
  private static let step = 0.05

  var body: some View {
    Rectangle()
      .fill(WhelkColor.hairline)
      .frame(width: 1)
      .frame(maxHeight: .infinity)
      .overlay {
        Color.clear
          .frame(width: Self.handleWidth)
          .contentShape(Rectangle())
          #if os(macOS)
            .pointerStyle(.columnResize)
          #endif
          .gesture(drag)
          .accessibilityElement()
          .accessibilityIdentifier("pane-divider")
          .accessibilityLabel(
            String(
              localized: "Pane divider",
              comment: "The VoiceOver label of the line between two sessions shown side by side."
            )
          )
          .accessibilityValue(split.formatted(.percent.precision(.fractionLength(0))))
          .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: resize(split + Self.step)
            case .decrement: resize(split - Self.step)
            @unknown default: break
            }
          }
      }
  }

  private var drag: some Gesture {
    DragGesture(minimumDistance: 1, coordinateSpace: .global)
      .onChanged { value in
        let start = dragStart ?? split
        dragStart = start
        guard width > 0 else { return }
        resize(start + value.translation.width / width)
      }
      .onEnded { _ in dragStart = nil }
  }
}

struct PaneHeader<Options: View>: View {
  let title: String
  let chrome: PaneChrome
  @ViewBuilder let options: () -> Options

  var body: some View {
    HStack(spacing: 12) {
      SwiftUI.Text(title)
        .font(WhelkFont.text(.headline))
        .foregroundStyle(WhelkColor.foreground)
        .lineLimit(1)
        .truncationMode(.tail)
        .accessibilityIdentifier("pane-title-\(chrome.name)")
      Spacer(minLength: 0)
      Menu {
        options()
      } label: {
        Label("Chat options", systemImage: "ellipsis.circle")
          .labelStyle(.iconOnly)
      }
      .menuIndicator(.hidden)
      .fixedSize()
      Button(action: chrome.close) {
        Label("Close this pane", systemImage: "xmark")
          .labelStyle(.iconOnly)
      }
      .buttonStyle(.borderless)
      .accessibilityIdentifier("pane-close-\(chrome.name)")
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(WhelkColor.surface)
    .overlay(alignment: .bottom) {
      Rectangle().fill(WhelkColor.hairline).frame(height: 1)
    }
  }
}
