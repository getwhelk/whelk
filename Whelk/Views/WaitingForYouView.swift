import SwiftUI
import WhelkKit

struct WaitingForYouView: View {
  let waiting: WaitingForYou
  var onOpen: (ConversationID) -> Void
  var onDismiss: () -> Void

  @Environment(AppEnvironment.self) private var appEnvironment
  @State private var answering: Set<String> = []
  @State private var failures: [String: String] = [:]

  var body: some View {
    NavigationStack {
      List {
        if waiting.unreadable > 0 {
          Text(
            "^[\(waiting.unreadable) session](inflect: true) could not be read. Open it to see why."
          )
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.danger)
          .listRowBackground(WhelkColor.background)
        }
        ForEach(waiting.entries) { entry in
          card(for: entry)
            .listRowBackground(WhelkColor.background)
        }
      }
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .overlay {
        if waiting.entries.isEmpty, waiting.unreadable == 0 {
          ContentUnavailableView {
            Label {
              Text("Nothing Waiting")
            } icon: {
              TuckFigure(width: 120)
            }
          } description: {
            Text("When a session asks for an approval or an answer, it shows up here.")
          }
        }
      }
      .navigationTitle(Text("Waiting for you"))
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Done") { onDismiss() }
        }
      }
    }
    .accessibilityIdentifier("waiting-for-you")
  }

  @ViewBuilder private func card(for entry: WaitingEntry) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(alignment: .firstTextBaseline) {
        Image(systemName: "hand.raised.fill")
          .foregroundStyle(WhelkColor.accent)
          .accessibilityHidden(true)
        Button {
          onOpen(entry.conversationID)
        } label: {
          Text(entry.sessionTitle)
            .font(WhelkFont.text(.subheadline).bold())
            .foregroundStyle(WhelkColor.foreground)
            .lineLimit(enlargedFrom: 1)
        }
        .buttonStyle(.plain)
        .accessibilityHint(Text("Opens the session"))
        Spacer(minLength: 8)
        if let askedAt = entry.askedAt {
          Text(askedAt, style: .relative)
            .ledgerData(11)
        }
      }
      Text(entry.label.title)
        .ledgerSectionLabel()
        .accessibilityIdentifier("waiting-label")
      Text(entry.request.title)
        .font(WhelkFont.text(.callout))
        .foregroundStyle(WhelkColor.foreground)
      if let detail = entry.request.detail, !detail.isEmpty {
        Text(detail)
          .ledgerData()
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(8)
          .ledgerCard()
      }
      if let failure = failures[entry.id] {
        Text(failure)
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.danger)
      }
      HStack {
        ForEach(entry.request.options, id: \.id) { option in
          Button(option.label) { answer(entry, with: option) }
            .buttonStyle(.bordered)
            .disabled(answering.contains(entry.id))
            .accessibilityIdentifier("waiting-\(option.id.rawValue)")
        }
      }
    }
    .padding(.vertical, 6)
    .accessibilityElement(children: .contain)
  }

  private func answer(_ entry: WaitingEntry, with option: PermissionOption) {
    Haptics.lightTap()
    answering.insert(entry.id)
    failures[entry.id] = nil
    Task {
      let failure = await appEnvironment.respondToPermission(
        conversationID: entry.conversationID,
        request: entry.request.requestID,
        option: option.id
      )
      answering.remove(entry.id)
      if let failure, !failure.likelyApplied {
        failures[entry.id] = failure.userMessage
      }
    }
  }
}
