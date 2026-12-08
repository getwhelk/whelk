import SwiftUI
import WhelkKit

struct DocumentReading: Identifiable, Hashable {
  let conversationID: ConversationID
  let documentID: String
  var id: String { conversationID.rawValue + "/" + documentID }
}

enum DocumentShelf {
  static func cards(in message: TranscriptMessage) -> [(id: ToolCallID, call: DocumentCall)] {
    message.segments.reduce(into: []) { cards, segment in
      guard case .toolCall(let view) = segment, view.status == .completed,
        let call = documentCall(name: view.name, arguments: view.arguments)
      else { return }
      cards.removeAll { $0.call.documentId == call.documentId }
      cards.append((view.id, call))
    }
  }

  static func documents(in records: [EventRecord]) -> [DocumentArtifact] {
    (try? RustProjector.logged(records)).map { foldDocuments(events: $0) } ?? []
  }
}

struct DocumentCard: View {
  let call: DocumentCall
  var onOpen: () -> Void

  var body: some View {
    Button(action: onOpen) {
      HStack(spacing: 10) {
        Image(systemName: "doc.richtext")
          .foregroundStyle(WhelkColor.accent)
          .accessibilityHidden(true)
        SwiftUI.Text(call.title)
          .font(WhelkFont.text(.callout))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(2)
        Spacer(minLength: 8)
        Image(systemName: "chevron.right")
          .font(.caption)
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityHidden(true)
      }
      .padding(10)
      .frame(maxWidth: .infinity, alignment: .leading)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .ledgerCard()
    .accessibilityIdentifier("document-card")
  }
}

struct DocumentReaderSheet: View {
  let reading: DocumentReading
  var compact = true

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @State private var document: DocumentArtifact?
  @State private var selected: Int?
  @State private var view = Pane.preview

  enum Pane: Hashable { case preview, markdown, changes }

  var body: some View {
    NavigationStack {
      ScrollView {
        if let document, let revision = revision(of: document) {
          VStack(alignment: .leading, spacing: 16) {
            if compact {
              SwiftUI.Text(document.title)
                .font(WhelkFont.text(.headline))
                .foregroundStyle(WhelkColor.foreground)
            }
            Picker(selection: $view) {
              SwiftUI.Text("Preview").tag(Pane.preview)
              SwiftUI.Text("Markdown").tag(Pane.markdown)
              SwiftUI.Text("Changes").tag(Pane.changes)
            } label: {
              EmptyView()
            }
            .pickerStyle(.segmented)
            pane(revision, in: document)
          }
          .padding()
        }
      }
      .background(WhelkColor.background)
      .navigationTitle(document?.title ?? "")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar { toolbar }
    }
    #if os(iOS)
      .presentationDetents(compact ? [.medium, .large] : [.large])
    #else
      .frame(minWidth: 560, minHeight: 520)
    #endif
    .task { await observe() }
  }

  @ViewBuilder private func pane(_ revision: DocumentRevision, in document: DocumentArtifact)
    -> some View
  {
    switch view {
    case .preview:
      MarkdownView(text: revision.markdown)
    case .markdown:
      SwiftUI.Text(revision.markdown)
        .font(.caption.monospaced())
        .textSelection(.enabled)
        .accessibilityIdentifier("document-markdown")
    case .changes:
      let index = index(in: document)
      let earlier = index > 0 ? document.revisions[index - 1].markdown : ""
      VStack(alignment: .leading, spacing: 0) {
        ForEach(
          Array(documentDiff(old: earlier, new: revision.markdown).enumerated()), id: \.offset
        ) {
          _, line in
          SwiftUI.Text(line.text.isEmpty ? " " : line.text)
            .font(.caption.monospaced())
            .foregroundStyle(
              line.kind == .addition
                ? WhelkColor.success
                : line.kind == .deletion ? WhelkColor.danger : WhelkColor.foreground
            )
            .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
      .accessibilityIdentifier("document-changes")
    }
  }

  @ToolbarContentBuilder private var toolbar: some ToolbarContent {
    ToolbarItem(placement: .confirmationAction) {
      Button("Done") { dismiss() }
    }
    if let document, let revision = revision(of: document) {
      ToolbarItemGroup(placement: .primaryAction) {
        Menu {
          ForEach(document.revisions.indices, id: \.self) { index in
            Button("Revision \(index + 1)") { selected = index }
          }
        } label: {
          SwiftUI.Text("Revision \(index(in: document) + 1) of \(document.revisions.count)")
        }
        .accessibilityIdentifier("document-revisions")
        Button("Copy") { Clipboard.copy(revision.markdown) }
        ShareLink("Share", item: revision.markdown)
      }
    }
  }

  private func index(in document: DocumentArtifact) -> Int {
    min(selected ?? document.revisions.count - 1, document.revisions.count - 1)
  }

  private func revision(of document: DocumentArtifact) -> DocumentRevision? {
    document.revisions.isEmpty ? nil : document.revisions[index(in: document)]
  }

  private func observe() async {
    let store = appEnvironment.conversations
    do {
      for try await _ in store.observeFinishedTurnCount() {
        let records = (try? store.events(for: reading.conversationID)) ?? []
        document = DocumentShelf.documents(in: records).first {
          $0.documentId == reading.documentID
        }
      }
    } catch {
    }
  }
}
