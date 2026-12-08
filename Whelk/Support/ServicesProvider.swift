#if os(macOS)
  import AppKit
  import UniformTypeIdentifiers
  import WhelkKit

  @MainActor
  final class ServicesProvider: NSObject {
    private let environment: AppEnvironment

    init(environment: AppEnvironment) {
      self.environment = environment
      super.init()
    }

    func register() {
      NSApplication.shared.servicesProvider = self
      NSUpdateDynamicServices()
    }

    @objc func newChatFromServices(
      _ pasteboard: NSPasteboard,
      userData: String?,
      error: AutoreleasingUnsafeMutablePointer<NSString>
    ) {
      let payload = payloadFromPasteboard(pasteboard)
      guard !payload.isEmpty else {
        error.pointee =
          String(
            localized: "Whelk couldn't read anything to send from that selection.",
            comment: "Shown by the macOS Services menu when the selection held no text or file.")
          as NSString
        return
      }
      environment.openSharedText(payload.text, attachments: payload.attachments)
      NSApplication.shared.activate(ignoringOtherApps: true)
    }

    struct Payload: Equatable {
      var text: String
      var attachments: [MessageAttachment]

      var isEmpty: Bool { text.isEmpty && attachments.isEmpty }
    }

    func payloadFromPasteboard(_ pasteboard: NSPasteboard) -> Payload {
      let selected =
        pasteboard.string(forType: .string)?
        .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""

      let urls = pasteboard.readObjects(forClasses: [NSURL.self]) as? [URL] ?? []
      let read = urls.compactMap(attachment(for:))
      let images = read.filter(\.kind.isImagePart)
      let documents = read.filter { !$0.kind.isImagePart }
      return Payload(
        text: promptText(selected, inlining: documents),
        attachments: images
      )
    }

    private func attachment(for url: URL) -> MessageAttachment? {
      guard url.isFileURL else { return nil }
      let scoped = url.startAccessingSecurityScopedResource()
      defer {
        if scoped { url.stopAccessingSecurityScopedResource() }
      }
      guard let data = try? Data(contentsOf: url) else { return nil }
      let type = UTType(filenameExtension: url.pathExtension)
      return attachmentForImport(data: data, type: type, filename: url.lastPathComponent)
    }
  }
#endif
