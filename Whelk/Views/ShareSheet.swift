import SwiftUI
import WhelkKit

#if os(iOS)
  import UIKit
#else
  import AppKit
#endif

struct ShareSheet {
  @MainActor
  static func present(_ items: [Any]) -> Bool {
    #if os(iOS)
      guard
        let scene = UIApplication.shared.connectedScenes
          .compactMap({ $0 as? UIWindowScene })
          .first(where: { $0.activationState == .foregroundActive }),
        let root = scene.keyWindow?.rootViewController
      else { return false }
      let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
      var presenter = root
      while let next = presenter.presentedViewController { presenter = next }
      if let popover = sheet.popoverPresentationController {
        popover.sourceView = presenter.view
        popover.sourceRect = CGRect(
          x: presenter.view.bounds.midX, y: presenter.view.bounds.midY, width: 0, height: 0)
        popover.permittedArrowDirections = []
      }
      presenter.present(sheet, animated: true)
      return true
    #else
      guard
        let window = NSApplication.shared.keyWindow ?? NSApplication.shared.mainWindow,
        let view = window.contentView
      else {
        return false
      }
      let picker = NSSharingServicePicker(items: items)
      picker.show(relativeTo: .zero, of: view, preferredEdge: .minY)
      return true
    #endif
  }
}

extension ShareSheet {
  @MainActor
  static func shareMarkdown(
    from store: ConversationStore,
    conversationID: ConversationID,
    title: String
  ) async -> String? {
    let markdown: String
    do {
      markdown = try await Task.detached {
        try store.exportMarkdown(for: conversationID, title: title)
      }.value
    } catch {
      return String(
        localized: "That conversation could not be read, so there was nothing to share.",
        comment: "Shown when exporting a transcript to share fails."
      )
    }
    let file: URL
    do {
      file = try TranscriptExportFile.write(title: title, markdown: markdown)
    } catch {
      return String(
        localized: "That transcript could not be prepared for sharing.",
        comment: "Shown when writing a transcript to share fails."
      )
    }
    guard present([file]) else {
      return String(
        localized: "The share sheet could not be opened, so nothing was shared.",
        comment: "Shown when the system share sheet cannot be presented."
      )
    }
    return nil
  }
}
