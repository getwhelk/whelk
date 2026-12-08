import SwiftUI
import WhelkKit

struct CodeBlockView: View {
  let code: String
  let language: String?

  @State private var highlights = HighlightCache()
  @State private var copied = false
  @State private var previewing = false

  private var isRenderableArtifact: Bool {
    artifactLanguage(language: language)
  }

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        SwiftUI.Text(language?.lowercased() ?? "code")
          .font(WhelkFont.text(.caption))
          .foregroundStyle(WhelkColor.secondary)
          .frame(minWidth: 44, alignment: .leading)
          .expandedHitRegion()
          .collapsedHitRegionLayout()
        Spacer()
        if isRenderableArtifact {
          Button {
            previewing = true
          } label: {
            Label("Preview", systemImage: "play.rectangle")
              .font(WhelkFont.text(.caption))
              .labelStyle(.titleAndIcon)
              .expandedHitRegion()
          }
          .buttonStyle(.borderless)
          .collapsedHitRegionLayout()
          .accessibilityLabel("Preview this HTML artifact")
        }
        Button(action: copy) {
          Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
            .font(WhelkFont.text(.caption))
            .labelStyle(.titleAndIcon)
            .expandedHitRegion()
        }
        .buttonStyle(.borderless)
        .collapsedHitRegionLayout()
        .accessibilityLabel(copied ? "Copied" : "Copy code")
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 6)
      .background(WhelkColor.surface)
      .draggable(DraggedText(text: code)) {
        DragPreviewCard(text: code, monospaced: true)
      }
      .contextMenu {
        Button(action: copy) {
          Label("Copy", systemImage: "doc.on.doc")
        }
        if isRenderableArtifact {
          Button {
            previewing = true
          } label: {
            Label("Preview", systemImage: "play.rectangle")
          }
        }
      }

      ScrollView(.horizontal, showsIndicators: false) {
        SwiftUI.Text(highlights.highlighted(code, language: language))
          .font(WhelkFont.mono(.callout))
          .textSelection(.enabled)
          .padding(12)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      .environment(\.layoutDirection, .leftToRight)
    }
    .ledgerCard()
    .ledgerSheet(isPresented: $previewing) {
      ArtifactPreviewSheet(html: code) { previewing = false }
    }
  }

  private func copy() {
    Clipboard.copy(code)
    Haptics.success()
    withAnimation {
      copied = true
    }
    Task {
      try? await Task.sleep(for: .seconds(1.5))
      withAnimation {
        copied = false
      }
    }
  }
}
