import CoreTransferable
import Foundation
import SwiftUI
import UniformTypeIdentifiers
import WhelkCore

enum ComposerDrop: Transferable {
  case url(URL)
  case text(String)

  static var transferRepresentation: some TransferRepresentation {
    ProxyRepresentation(importing: { (url: URL) in ComposerDrop.url(url) })
    ProxyRepresentation(importing: { (text: String) in ComposerDrop.text(text) })
  }

  var item: String {
    switch self {
    case .url(let url): url.absoluteString
    case .text(let text): text
    }
  }

  var kind: DroppedItem {
    classifyDroppedItem(item: item)
  }

  var attachmentURL: URL? {
    guard kind == .attachment else { return nil }
    switch self {
    case .url(let url): return url
    case .text(let text): return URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines))
    }
  }
}

extension ComposerDraft {
  func insertDropped(_ dropped: String) {
    let (start, end) = selectedUTF8Range()
    let edit = insertDroppedText(
      text: text, start: UInt32(start), end: UInt32(end), dropped: dropped)
    text = edit.text
    let utf8 = text.utf8
    let caret =
      String.Index(utf8.index(utf8.startIndex, offsetBy: Int(edit.caret)), within: text)
      ?? text.endIndex
    selection = TextSelection(insertionPoint: caret)
  }

  private func selectedUTF8Range() -> (Int, Int) {
    let utf8 = text.utf8
    guard let selection, case .selection(let range) = selection.indices else {
      return (utf8.count, utf8.count)
    }
    func offset(_ index: String.Index) -> Int {
      utf8.distance(
        from: utf8.startIndex, to: index.samePosition(in: utf8) ?? utf8.endIndex)
    }
    return (offset(range.lowerBound), offset(range.upperBound))
  }
}

struct DraggedText: Transferable {
  let text: String

  var link: String? {
    draggedLink(text: text)
  }

  static var transferRepresentation: some TransferRepresentation {
    DataRepresentation(exportedContentType: .url) { dragged in
      Data((dragged.link ?? "").utf8)
    }
    .exportingCondition { $0.link != nil }
    ProxyRepresentation(exporting: \.text)
  }
}

struct DragPreviewCard: View {
  let text: String
  var monospaced = false

  var body: some View {
    SwiftUI.Text(verbatim: text)
      .font(monospaced ? .system(.callout, design: .monospaced) : WhelkFont.text(.callout))
      .foregroundStyle(WhelkColor.foreground)
      .lineLimit(4)
      .padding(10)
      .frame(maxWidth: 280, alignment: .leading)
      .background(WhelkColor.surface)
      .overlay(Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
  }
}

func composerDrops(_ drops: [ComposerDrop]) -> (attachments: [URL], text: [String]) {
  var attachments: [URL] = []
  var text: [String] = []
  for drop in drops {
    switch drop.kind {
    case .attachment:
      if let url = drop.attachmentURL { attachments.append(url) }
    case .composerText:
      text.append(drop.item)
    case .ignored:
      continue
    }
  }
  return (attachments, text)
}
