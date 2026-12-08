import Foundation
import Testing
import UniformTypeIdentifiers
import WhelkKit

@testable import Whelk

@Suite struct DocumentIngestTests {

  private func textAttachment(_ string: String, name: String = "notes.txt") -> MessageAttachment {
    MessageAttachment(kind: .text, mimeType: "text/plain", filename: name, data: Data(string.utf8))
  }

  @Test("no attachments leaves the prompt unchanged")
  func promptUnchangedWithoutDocuments() {
    #expect(promptText("hello", inlining: []) == "hello")
  }

  @Test("a text document is inlined under a filename label")
  func inlinesTextDocument() {
    let result = promptText(
      "summarize this", inlining: [textAttachment("line one\nline two", name: "spec.md")])
    #expect(result.contains("summarize this"))
    #expect(result.contains("Attached file \"spec.md\":"))
    #expect(result.contains("line one\nline two"))
  }

  @Test("images are not inlined as text")
  func imagesNotInlined() {
    let image = MessageAttachment(
      kind: .image, mimeType: "image/png", filename: "p.png", data: Data([0x89, 0x50]))
    #expect(promptText("look", inlining: [image]) == "look")
  }

  @Test("a document with empty prompt text yields just the document block")
  func documentOnlyPrompt() {
    let result = promptText("", inlining: [textAttachment("the whole content", name: "a.txt")])
    #expect(result == "Attached file \"a.txt\":\nthe whole content")
  }

  @Test("multiple documents are each inlined")
  func multipleDocuments() {
    let result = promptText(
      "compare",
      inlining: [
        textAttachment("alpha", name: "one.txt"),
        textAttachment("beta", name: "two.txt"),
      ])
    #expect(result.contains("one.txt"))
    #expect(result.contains("two.txt"))
    #expect(result.contains("alpha"))
    #expect(result.contains("beta"))
  }

  @Test("a document with no extractable text still yields a labeled note")
  func noTextDocumentIsNoted() {
    let scan = MessageAttachment(
      kind: .pdf, mimeType: "application/pdf", filename: "scan.pdf", data: Data([0, 1, 2]))
    let result = promptText("read this", inlining: [scan])
    #expect(result.contains("read this"))
    #expect(result.contains("scan.pdf"))
    #expect(result.contains("no extractable text"))
  }

  @Test("PDF bytes classify as a .pdf attachment")
  func classifiesPDF() {
    let a = attachmentForImport(data: Data("%PDF-1.4".utf8), type: .pdf, filename: "doc.pdf")
    #expect(a?.kind == .pdf)
  }

  @Test("plain-text bytes classify as a .text attachment")
  func classifiesText() {
    let a = attachmentForImport(data: Data("hi".utf8), type: .plainText, filename: "n.txt")
    #expect(a?.kind == .text)
  }

  @Test("a typeless UTF-8 payload falls back to .text")
  func typelessUTF8IsText() {
    let a = attachmentForImport(data: Data("dropped text".utf8), type: nil, filename: nil)
    #expect(a?.kind == .text)
  }

  @Test("typeless non-UTF-8 bytes are not ingested")
  func typelessBinaryRejected() {
    let a = attachmentForImport(data: Data([0xFF, 0xFE, 0x00, 0x01]), type: nil, filename: nil)
    #expect(a == nil)
  }

  @Test("documentText decodes a text attachment and skips images")
  func extractsText() {
    #expect(documentText(from: textAttachment("body")) == "body")
    let image = MessageAttachment(
      kind: .image, mimeType: "image/png", filename: nil, data: Data([1, 2, 3]))
    #expect(documentText(from: image) == nil)
  }

  @Test("undecodable PDF bytes yield no text rather than crashing")
  func badPDFYieldsNil() {
    let bogus = MessageAttachment(
      kind: .pdf, mimeType: "application/pdf", filename: "x.pdf", data: Data([0, 1, 2]))
    #expect(documentText(from: bogus) == nil)
  }
}
