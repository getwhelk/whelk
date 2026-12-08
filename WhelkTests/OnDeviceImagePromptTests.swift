import Foundation
import Testing
import WhelkKit

@testable import Whelk

struct OnDeviceImagePromptTests {
  static let onePixelPNG = Data(
    base64Encoded:
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
  )!

  @Test func onlyImagePartsRideToTheModelAndInOrder() {
    let messages = [
      ChatMessage(
        role: .user, content: "look at these",
        attachments: [
          MessageAttachment(kind: .image, mimeType: "image/png", data: Data([1])),
          MessageAttachment(kind: .pdf, mimeType: "application/pdf", data: Data([2])),
          MessageAttachment(kind: .image, mimeType: "image/png", data: Data([3])),
          MessageAttachment(kind: .text, mimeType: "text/plain", data: Data([4])),
        ])
    ]
    #expect(FoundationModelsChatSession.imageData(from: messages) == [Data([1]), Data([3])])
  }

  @Test func aValidImageDecodesAndAByteStringTheDecoderCannotReadDoesNot() {
    #expect(FoundationModelsChatSession.cgImage(from: Self.onePixelPNG) != nil)
    #expect(FoundationModelsChatSession.cgImage(from: Data([0, 1, 2, 3, 4])) == nil)
    #expect(FoundationModelsChatSession.cgImage(from: Data()) == nil)
  }

  @Test func cgImagesDecodesTheImagePartsAndDropsOneItCannotRead() {
    let messages = [
      ChatMessage(
        role: .user, content: "x",
        attachments: [
          MessageAttachment(kind: .image, mimeType: "image/png", data: Self.onePixelPNG),
          MessageAttachment(kind: .image, mimeType: "image/png", data: Data([9, 9, 9])),
          MessageAttachment(kind: .text, mimeType: "text/plain", data: Self.onePixelPNG),
        ])
    ]
    #expect(FoundationModelsChatSession.cgImages(from: messages).count == 1)
  }
}
