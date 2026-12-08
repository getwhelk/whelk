#if os(iOS)
  import ActivityKit
  import SwiftUI
  import WidgetKit

  @available(iOS 16.1, *)
  struct ArmedSessionActivity: Widget {
    var body: some WidgetConfiguration {
      ActivityConfiguration(for: ArmedSessionAttributes.self) { context in
        lockScreen(context)
          .activityBackgroundTint(WhelkColor.background)
          .activitySystemActionForegroundColor(WhelkColor.accent)
      } dynamicIsland: { context in
        DynamicIsland {
          DynamicIslandExpandedRegion(.leading) {
            Label {
              Text(context.attributes.sessionName)
                .foregroundStyle(WhelkColor.foreground)
            } icon: {
              Image(systemName: "hammer.fill")
                .foregroundStyle(WhelkColor.work)
            }
            .font(.caption)
            .lineLimit(1)
          }
          DynamicIslandExpandedRegion(.trailing) {
            Text(context.state.since, style: .timer)
              .font(.caption.monospaced())
              .foregroundStyle(WhelkColor.secondary)
              .frame(maxWidth: .infinity, alignment: .trailing)
          }
          DynamicIslandExpandedRegion(.bottom) {
            Text(status(for: context.state.phase))
              .font(.footnote)
          }
        } compactLeading: {
          Image(systemName: symbol(for: context.state.phase))
            .foregroundStyle(
              context.state.phase == .waitingForYou ? WhelkColor.accent : WhelkColor.work)
        } compactTrailing: {
          Text(context.state.since, style: .timer)
            .font(.caption2.monospaced())
            .frame(maxWidth: 44)
        } minimal: {
          Image(systemName: symbol(for: context.state.phase))
            .foregroundStyle(
              context.state.phase == .waitingForYou ? WhelkColor.accent : WhelkColor.work)
        }
      }
    }

    @ViewBuilder
    private func lockScreen(_ context: ActivityViewContext<ArmedSessionAttributes>) -> some View {
      HStack(spacing: 12) {
        AppIconGlyph(kind: AppIconPreference.current(), size: 28)
        Image(systemName: symbol(for: context.state.phase))
          .foregroundStyle(
            context.state.phase == .waitingForYou ? WhelkColor.accent : WhelkColor.work)
        VStack(alignment: .leading, spacing: 2) {
          Text(context.attributes.sessionName)
            .font(.callout)
            .lineLimit(1)
          HStack(spacing: 6) {
            Text(status(for: context.state.phase))
            if let host = context.attributes.host {
              Text(host).monospaced()
            }
          }
          .font(.caption2)
          .foregroundStyle(WhelkColor.secondary)
          .lineLimit(1)
        }
        Spacer(minLength: 8)
        Text(context.state.since, style: .timer)
          .font(.caption.monospaced())
          .foregroundStyle(WhelkColor.secondary)
      }
      .padding(14)
    }

    private func symbol(for phase: ArmedSessionAttributes.ContentState.Phase) -> String {
      switch phase {
      case .working: "circle.dotted"
      case .waitingForYou: "hand.raised.fill"
      }
    }

    private func status(for phase: ArmedSessionAttributes.ContentState.Phase) -> String {
      switch phase {
      case .working:
        String(localized: "Working", comment: "Live Activity status while an agent turn runs.")
      case .waitingForYou:
        String(
          localized: "Waiting for you",
          comment: "Live Activity status when an agent is parked on an approval.")
      }
    }
  }

  @main
  struct WhelkWidgets: WidgetBundle {
    var body: some Widget {
      if #available(iOS 16.1, *) {
        ArmedSessionActivity()
      }
      NewChatWidget()
      NewChatControl()
    }
  }
#endif
