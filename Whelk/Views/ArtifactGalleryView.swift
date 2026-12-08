import SwiftUI
import WhelkKit

struct ArtifactGalleryView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  var onOpenConversation: (ConversationID) -> Void

  @State private var artifacts: [Artifact] = []
  @State private var titles: [ConversationID: String] = [:]
  @State private var previewing: Artifact?
  @State private var documents: [DocumentArtifact] = []
  @State private var reading: DocumentReading?

  var body: some View {
    List {
      if !documents.isEmpty {
        Section("Documents") {
          ForEach(documents, id: \.self) { document in
            Button {
              reading = DocumentReading(
                conversationID: ConversationID(document.conversationId),
                documentID: document.documentId)
            } label: {
              VStack(alignment: .leading, spacing: 3) {
                Text(document.title)
                  .foregroundStyle(WhelkColor.foreground)
                Text("Revision \(document.revisions.count)")
                  .font(WhelkFont.ui(12))
                  .foregroundStyle(WhelkColor.secondary)
              }
            }
            .accessibilityIdentifier("gallery-document")
          }
        }
      }
      if documents.isEmpty, artifacts.isEmpty {
        ContentUnavailableView {
          Label("No artifacts yet", systemImage: "square.on.square")
        } description: {
          Text(
            "When a reply contains an HTML block, it appears here and renders in a preview that never reaches the network."
          )
        }
      }
      ForEach(artifacts) { artifact in
        ArtifactRow(artifact: artifact, conversationTitle: titles[artifact.conversationID])
          .contentShape(Rectangle())
          .onTapGesture { previewing = artifact }
          .accessibilityElement(children: .combine)
          .accessibilityAddTraits(.isButton)
          .contextMenu {
            Button {
              previewing = artifact
            } label: {
              Label("Preview", systemImage: "play.rectangle")
            }
            Button {
              onOpenConversation(artifact.conversationID)
            } label: {
              Label("Open Chat", systemImage: "bubble.left")
            }
            Button {
              Clipboard.copy(artifact.html)
            } label: {
              Label("Copy HTML", systemImage: "doc.on.doc")
            }
          }
      }
    }
    .navigationTitle("Artifacts")
    #if os(macOS)
      .frame(minWidth: 460, idealWidth: 540, minHeight: 420)
    #endif
    .ledgerSheet(item: $previewing) { artifact in
      ArtifactPreviewSheet(html: artifact.html) { previewing = nil }
    }
    .ledgerSheet(item: $reading) { shown in
      DocumentReaderSheet(reading: shown).environment(appEnvironment)
    }
    .task { await observe() }
  }

  private func observe() async {
    let store = appEnvironment.conversations
    do {
      for try await _ in store.observeFinishedTurnCount() {
        refresh(from: store)
      }
    } catch {
    }
  }

  private func refresh(from store: ConversationStore) {
    artifacts = (try? store.artifacts()) ?? []
    documents = DocumentShelf.documents(in: (try? store.allEvents()) ?? [])
    titles = Dictionary(
      ((try? store.conversations()) ?? []).map { ($0.id, $0.title) },
      uniquingKeysWith: { first, _ in first }
    )
  }
}

private struct ArtifactRow: View {
  let artifact: Artifact
  let conversationTitle: String?

  var body: some View {
    VStack(alignment: .leading, spacing: 3) {
      Text(artifact.title)
        .foregroundStyle(WhelkColor.foreground)
      HStack(spacing: 8) {
        if let conversationTitle, !conversationTitle.isEmpty {
          Text(conversationTitle)
            .font(WhelkFont.ui(12))
            .foregroundStyle(WhelkColor.secondary)
            .lineLimit(1)
        }
        Text(artifact.createdAt, format: .dateTime.year().month().day().hour().minute())
          .font(WhelkFont.data(11))
          .foregroundStyle(WhelkColor.secondary)
      }
    }
    .padding(.vertical, 2)
  }
}
