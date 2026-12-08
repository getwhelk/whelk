import UIKit
import UniformTypeIdentifiers

final class ShareViewController: UIViewController {
  static let maxFileBytes = 25 * 1024 * 1024

  private var refusals: [String] = []

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .clear
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    Task { await handleShare() }
  }

  private func handleShare() async {
    let (shared, files) = await sharedContent()
    let outcome = shareURL(text: shared, files: files)
    if let problem = outcome.problem {
      refusals.append(problem)
    }
    let finish: () -> Void = { [weak self] in
      guard let self else { return }
      guard let url = outcome.url else {
        self.extensionContext?.completeRequest(returningItems: nil)
        return
      }
      self.openHostApp(url) { [weak self] in
        self?.extensionContext?.completeRequest(returningItems: nil)
      }
    }
    if refusals.isEmpty {
      finish()
    } else {
      say(refusals.joined(separator: "\n\n"), then: finish)
    }
  }

  private func say(_ sentence: String, then: @escaping () -> Void) {
    let alert = UIAlertController(title: nil, message: sentence, preferredStyle: .alert)
    alert.addAction(
      UIAlertAction(
        title: String(localized: "OK", comment: "Dismisses the share refusal alert."),
        style: .default
      ) { _ in then() })
    present(alert, animated: true)
  }

  private func sharedContent() async -> (text: String?, files: [(SharedInbox.Drop.File, Data)]) {
    let providers =
      (extensionContext?.inputItems as? [NSExtensionItem])?
      .flatMap { $0.attachments ?? [] } ?? []
    var texts: [String] = []
    var files: [(SharedInbox.Drop.File, Data)] = []

    for provider in providers {
      if let file = await loadFile(from: provider) {
        files.append(file)
        continue
      }
      if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
        let url = try? await provider.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL
      {
        texts.append(url.absoluteString)
      } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
        let shared = try? await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier)
          as? String
      {
        texts.append(shared)
      } else if provider.hasItemConformingToTypeIdentifier(UTType.text.identifier),
        let shared = try? await provider.loadItem(forTypeIdentifier: UTType.text.identifier)
          as? String
      {
        texts.append(shared)
      }
    }
    let text = texts.isEmpty ? nil : texts.joined(separator: "\n\n")
    return (text, files)
  }

  private func loadFile(from provider: NSItemProvider) async -> (SharedInbox.Drop.File, Data)? {
    let candidates: [(UTType, String)] = [
      (.image, "image"),
      (.pdf, "pdf"),
      (.plainText, "text"),
    ]
    for (type, kind) in candidates {
      guard provider.hasItemConformingToTypeIdentifier(type.identifier) else { continue }
      if type == .plainText,
        !provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
      {
        continue
      }
      guard let url = await fileURL(from: provider, type: type) else { continue }
      defer { try? FileManager.default.removeItem(at: url) }
      let size =
        (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?
        .intValue
      guard let size else {
        refusals.append(
          String(
            localized:
              "\(url.lastPathComponent) could not be measured, and a share takes up to \(Self.maxFileBytes / (1024 * 1024)) MB. Attach it from inside Whelk instead.",
            comment: "Refusal shown when a shared file's size cannot be read."
          )
        )
        return nil
      }
      if size > Self.maxFileBytes {
        refusals.append(
          String(
            localized:
              "\(url.lastPathComponent) is \(String(format: "%.1f", Double(size) / 1_048_576)) MB, and a share takes up to \(Self.maxFileBytes / (1024 * 1024)) MB. Attach it from inside Whelk instead.",
            comment: "Refusal shown when a shared file exceeds the size cap."
          )
        )
        return nil
      }
      guard let data = try? Data(contentsOf: url), !data.isEmpty else { continue }
      let filename = url.lastPathComponent
      let mime =
        UTType(filenameExtension: url.pathExtension)?.preferredMIMEType
        ?? concreteMIMEType(from: provider, conformingTo: type)
        ?? SharedInbox.sniffedMIMEType(of: data)
        ?? type.preferredMIMEType
        ?? "application/octet-stream"
      return (
        SharedInbox.Drop.File(
          kind: kind,
          mimeType: mime,
          filename: filename,
          storedAs: UUID().uuidString + "."
            + (url.pathExtension.isEmpty ? "bin" : url.pathExtension)
        ),
        data
      )
    }
    return nil
  }

  private func concreteMIMEType(from provider: NSItemProvider, conformingTo type: UTType) -> String?
  {
    for identifier in provider.registeredTypeIdentifiers {
      guard let candidate = UTType(identifier), candidate.conforms(to: type) else { continue }
      if let mime = candidate.preferredMIMEType { return mime }
    }
    return nil
  }

  private func fileURL(from provider: NSItemProvider, type: UTType) async -> URL? {
    await withCheckedContinuation { continuation in
      _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, _ in
        guard let url else {
          continuation.resume(returning: nil)
          return
        }
        let copy = FileManager.default.temporaryDirectory
          .appendingPathComponent(UUID().uuidString)
          .appendingPathExtension(url.pathExtension)
        try? FileManager.default.copyItem(at: url, to: copy)
        continuation.resume(
          returning: FileManager.default.fileExists(atPath: copy.path) ? copy : nil)
      }
    }
  }

  private func shareURL(
    text: String?, files: [(SharedInbox.Drop.File, Data)]
  ) -> (url: URL?, problem: String?) {
    let limit = 6000
    var components = URLComponents()
    components.scheme = "whelk"
    components.host = "share"

    if files.isEmpty, let text, !text.isEmpty, text.count <= limit {
      components.queryItems = [URLQueryItem(name: "text", value: text)]
      return (components.url, nil)
    }
    guard !files.isEmpty || (text?.isEmpty == false) else { return (nil, nil) }

    do {
      let id = try SharedInbox.write(text: text, files: files)
      components.queryItems = [URLQueryItem(name: "inbox", value: id)]
      return (components.url, nil)
    } catch {
      let lost =
        files.isEmpty
        ? nil
        : String(
          localized:
            "Whelk could not keep the shared file (\(error.localizedDescription)). It was left out.",
          comment: "Shown when a shared file could not be written to the inbox."
        )
      guard let text, !text.isEmpty else { return (nil, lost) }
      let capped =
        text.count > limit
        ? String(text.prefix(limit)) + "\n\n"
          + String(
            localized: "… (truncated: shared text was too long)",
            comment: "Appended when shared text is truncated to fit the share URL."
          )
        : text
      components.queryItems = [URLQueryItem(name: "text", value: capped)]
      return (components.url, lost)
    }
  }

  private func openHostApp(_ url: URL, completion: @escaping @MainActor () -> Void) {
    if let context = extensionContext {
      let fallback: @MainActor () -> Void = { [weak self] in
        self?.openHostAppThroughResponderChain(url, completion: completion)
      }
      context.open(url) { opened in
        Task { @MainActor in
          if opened {
            completion()
          } else {
            fallback()
          }
        }
      }
      return
    }
    openHostAppThroughResponderChain(url, completion: completion)
  }

  private func openHostAppThroughResponderChain(
    _ url: URL, completion: @escaping @MainActor () -> Void
  ) {
    let selector = NSSelectorFromString("openURL:options:completionHandler:")
    var responder: UIResponder? = self
    while let current = responder {
      if let application = current as? UIApplication, application.responds(to: selector) {
        typealias OpenURL =
          @convention(c) (
            NSObject, Selector, NSURL, NSDictionary, @convention(block) (Bool) -> Void
          ) -> Void
        let method = unsafeBitCast(application.method(for: selector), to: OpenURL.self)
        method(application, selector, url as NSURL, NSDictionary()) { _ in
          Task { @MainActor in completion() }
        }
        return
      }
      responder = current.next
    }
    completion()
  }
}
