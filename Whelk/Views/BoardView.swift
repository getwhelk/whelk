import SwiftUI
import WhelkKit

enum Board {
  static func logged(_ records: [EventRecord]) -> [LoggedEvent] {
    let encoder = JSONEncoder()
    return records.compactMap { record in
      guard let data = try? encoder.encode(record.event) else { return nil }
      return LoggedEvent(
        conversationId: record.conversationID.rawValue,
        timestampMs: Int64((record.timestamp.timeIntervalSince1970 * 1000).rounded()),
        eventJson: String(decoding: data, as: UTF8.self))
    }
  }

  static func cards(in project: ProjectID, store: ConversationStore) -> [BoardCard] {
    let ids = ((try? store.conversations()) ?? []).filter { $0.projectId == project }.map(\.id)
    let records = ids.flatMap { (try? store.events(for: $0)) ?? [] }
    return foldBoard(events: logged(records))
  }

  static func prompt(_ prompt: String, in conversation: ConversationID, store: ConversationStore)
    -> String
  {
    let records = (try? store.events(for: conversation)) ?? []
    guard let note = boardEditNote(events: logged(records)) else { return prompt }
    return note + "\n\n" + prompt
  }
}

struct BoardView: View {
  let project: ProjectID

  @Environment(AppEnvironment.self) private var appEnvironment
  @State private var cards: [BoardCard] = []

  var body: some View {
    ScrollView {
      if cards.isEmpty {
        SwiftUI.Text("No cards yet. When an agent in this project pins a card, it shows here.")
          .font(WhelkFont.text(.callout))
          .foregroundStyle(WhelkColor.foreground)
          .padding()
      }
      LazyVGrid(columns: columns, alignment: .leading, spacing: 12) {
        ForEach(cards, id: \.self) { card in
          BoardCardView(card: card, onEdit: edit)
        }
      }
      .padding()
    }
    .background(WhelkColor.background)
    .navigationTitle("Board")
    .inlineNavigationTitle()
    .task { await observe() }
  }

  private let columns = [GridItem(.adaptive(minimum: 240), alignment: .top)]

  private func edit(_ card: BoardCard, item: UInt32, value: String) {
    try? appEnvironment.conversations.append(
      .cardEdit(CardEdit(cardID: card.cardId, item: Int(item), value: value)),
      to: ConversationID(card.conversationId))
    cards = Board.cards(in: project, store: appEnvironment.conversations)
  }

  private func observe() async {
    let store = appEnvironment.conversations
    do {
      for try await _ in store.observeFinishedTurnCount() {
        cards = Board.cards(in: project, store: store)
      }
    } catch {
    }
  }
}

private struct BoardCardView: View {
  let card: BoardCard
  var onEdit: (BoardCard, UInt32, String) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      SwiftUI.Text(card.title)
        .font(WhelkFont.text(.headline))
        .foregroundStyle(WhelkColor.foreground)
      switch card.kind {
      case "checklist": checklist
      case "table": table
      default: status
      }
    }
    .padding(12)
    .frame(maxWidth: .infinity, alignment: .leading)
    .ledgerCard()
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("board-card")
  }

  @ViewBuilder private var status: some View {
    if !card.state.isEmpty {
      SwiftUI.Text(card.state)
        .font(WhelkFont.text(.caption).bold())
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .foregroundStyle(WhelkColor.sealText)
        .background(WhelkColor.seal, in: Capsule())
    }
    if !card.line.isEmpty {
      SwiftUI.Text(card.line)
        .font(WhelkFont.text(.callout))
        .foregroundStyle(WhelkColor.foreground)
    }
  }

  private var checklist: some View {
    ForEach(Array(card.items.enumerated()), id: \.offset) { index, item in
      Button {
        onEdit(card, UInt32(index), boardItemValue(done: !item.done))
      } label: {
        Label {
          SwiftUI.Text(item.text).foregroundStyle(WhelkColor.foreground)
        } icon: {
          Image(systemName: item.done ? "checkmark.square" : "square")
            .foregroundStyle(item.done ? WhelkColor.accent : WhelkColor.secondary)
        }
      }
      .buttonStyle(.plain)
      .accessibilityAddTraits(item.done ? .isSelected : [])
      .accessibilityIdentifier("board-item-\(index)")
    }
  }

  private var table: some View {
    Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 6) {
      GridRow {
        ForEach(Array(card.columns.enumerated()), id: \.offset) { _, column in
          SwiftUI.Text(column)
            .font(WhelkFont.data(11))
            .textCase(.uppercase)
            .foregroundStyle(WhelkColor.secondary)
        }
      }
      ForEach(Array(card.rows.enumerated()), id: \.offset) { row, cells in
        GridRow {
          ForEach(Array(cells.enumerated()), id: \.offset) { column, cell in
            BoardCell(text: cell) { value in
              let item = boardCellItem(
                columns: UInt32(card.columns.count), row: UInt32(row), column: UInt32(column))
              onEdit(card, item, value)
            }
          }
        }
      }
    }
  }
}

private struct BoardCell: View {
  let text: String
  var onCommit: (String) -> Void
  @State private var draft = ""

  var body: some View {
    TextField("", text: $draft)
      .font(WhelkFont.text(.callout))
      .onAppear { draft = text }
      .onChange(of: text) { _, new in draft = new }
      .onSubmit { if draft != text { onCommit(draft) } }
  }
}
