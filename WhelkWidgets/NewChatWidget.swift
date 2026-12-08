#if os(iOS)
  import AppIntents
  import SwiftUI
  import WidgetKit

  let newChatLink = URL(string: "whelk://new")!
  let newChatTitle = String(
    localized: "New Chat", comment: "The name of the widget and the control that open a new chat.")

  struct NewChatWidget: Widget {
    var body: some WidgetConfiguration {
      StaticConfiguration(kind: "app.whelk.new-chat", provider: NewChatTimeline()) { _ in
        NewChatWidgetView()
      }
      .configurationDisplayName(newChatTitle)
      .description(
        String(
          localized: "Opens a new chat. Arm it with an agent from the composer for a Work task.",
          comment: "The description of the widget that opens a new chat.")
      )
      .supportedFamilies([.systemSmall, .accessoryCircular, .accessoryRectangular])
    }
  }

  struct NewChatControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
      StaticControlConfiguration(kind: "app.whelk.new-chat-control") {
        ControlWidgetButton(action: OpenURLIntent(newChatLink)) {
          Label(newChatTitle, systemImage: "square.and.pencil")
        }
      }
      .displayName(
        LocalizedStringResource(
          "New Chat", comment: "The name of the widget and the control that open a new chat."))
    }
  }

  struct NewChatTimeline: TimelineProvider {
    struct Entry: TimelineEntry {
      let date: Date
    }

    func placeholder(in context: Context) -> Entry { Entry(date: .now) }

    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
      completion(Entry(date: .now))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
      completion(Timeline(entries: [Entry(date: .now)], policy: .never))
    }
  }

  struct NewChatWidgetView: View {
    @Environment(\.widgetFamily) private var family

    var body: some View {
      content
        .widgetURL(newChatLink)
        .containerBackground(for: .widget) {
          family == .systemSmall ? WhelkColor.surface : Color.clear
        }
    }

    @ViewBuilder private var content: some View {
      switch family {
      case .accessoryCircular:
        ZStack {
          AccessoryWidgetBackground()
          Image(systemName: "square.and.pencil")
            .font(.title3)
        }
        .accessibilityLabel(newChatTitle)
      case .accessoryRectangular:
        Label(newChatTitle, systemImage: "square.and.pencil")
          .font(.headline)
      default:
        VStack(alignment: .leading, spacing: 8) {
          HStack(alignment: .top, spacing: 8) {
            Image(systemName: "square.and.pencil")
              .font(.title2)
              .foregroundStyle(WhelkColor.accent)
            Spacer(minLength: 0)
            AppIconGlyph(kind: AppIconPreference.current(), size: 24)
          }
          Spacer(minLength: 0)
          Text(newChatTitle)
            .font(.headline)
            .foregroundStyle(WhelkColor.foreground)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
      }
    }
  }
#endif
