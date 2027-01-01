import Foundation
import UniformTypeIdentifiers
import WhelkKit

#if canImport(PDFKit)
  import PDFKit
#endif

func attachmentForImport(data: Data, type: UTType?, filename: String?) -> MessageAttachment? {
  let mime = type?.preferredMIMEType
  guard
    let rule = ingestRule(mimeType: mime, bytes: data)
      ?? (type?.conforms(to: .text) == true
        ? ingestRule(mimeType: "text/plain", bytes: data) : nil)
  else { return nil }
  switch rule.kind {
  case .image:
    return imageAttachmentForUpload(data: data, mimeType: rule.mimeType, filename: filename)
  case .pdf:
    return MessageAttachment(kind: .pdf, mimeType: rule.mimeType, filename: filename, data: data)
  case .text:
    return MessageAttachment(kind: .text, mimeType: rule.mimeType, filename: filename, data: data)
  }
}

func attachmentRefusal(data: Data, type: UTType?) -> IngestRefusal? {
  let mime = type?.preferredMIMEType
  guard let refusal = ingestRefusal(mimeType: mime, bytes: data) else { return nil }
  if refusal == .tooLarge { return .tooLarge }
  if type?.conforms(to: .text) == true,
    ingestRule(mimeType: "text/plain", bytes: data) != nil
  {
    return nil
  }
  return refusal
}

func documentText(from attachment: MessageAttachment) -> String? {
  switch attachment.kind {
  case .image:
    return nil
  case .text:
    return ingestText(bytes: attachment.data)
  case .pdf:
    #if canImport(PDFKit)
      guard let document = PDFDocument(data: attachment.data) else { return nil }
      let text = document.string?.trimmingCharacters(in: .whitespacesAndNewlines)
      return (text?.isEmpty ?? true) ? nil : text
    #else
      return nil
    #endif
  }
}

func promptText(
  _ text: String,
  inlining attachments: [MessageAttachment],
  extract: (MessageAttachment) -> String? = documentText
) -> String {
  promptWithDocuments(
    text: text,
    documents: attachments.filter { !$0.kind.isImagePart }.map {
      PromptDocument(name: $0.filename, text: extract($0))
    })
}

struct WorkTurnPrompt: Equatable {
  var text: String
  var images: [String]
}

func workTurnPrompt(
  _ text: String,
  attaching attachments: [MessageAttachment],
  extract: (MessageAttachment) -> String? = documentText
) -> WorkTurnPrompt {
  WorkTurnPrompt(
    text: promptText(text, inlining: attachments, extract: extract),
    images: attachments.filter { $0.kind.isImagePart }.map(\.dataURL)
  )
}
