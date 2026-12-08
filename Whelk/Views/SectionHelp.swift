import SwiftUI
import WhelkKit

struct SectionHelpButton: View {
  let text: LocalizedStringKey
  var docs: URL?
  @State private var shown = false

  init(_ text: LocalizedStringKey, docs: URL? = nil) {
    self.text = text
    self.docs = docs
  }

  var body: some View {
    Button {
      shown = true
    } label: {
      Image(systemName: "info.circle")
        .foregroundStyle(WhelkColor.accent)
    }
    .buttonStyle(.plain)
    .accessibilityLabel("More information")
    .ledgerPopover(isPresented: $shown) {
      SectionHelpContent(text: text, docs: docs)
    }
  }
}

private struct SectionHelpContent: View {
  let text: LocalizedStringKey
  var docs: URL?

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text(text)
        .font(WhelkFont.text(.callout))
        .foregroundStyle(WhelkColor.foreground)
        .fixedSize(horizontal: false, vertical: true)
      if let docs {
        Link("Learn more", destination: docs)
          .font(WhelkFont.text(.callout))
      }
    }
    .padding()
    .frame(idealWidth: 300, maxWidth: 340, alignment: .leading)
  }
}

@MainActor
func ledgerSectionHeader(
  _ title: LocalizedStringKey,
  help: LocalizedStringKey? = nil,
  docs: URL? = nil
) -> some View {
  HStack(spacing: 8) {
    Text(title).ledgerSectionLabel()
    if let help {
      Spacer(minLength: 8)
      SectionHelpButton(help, docs: docs)
    }
  }
}
