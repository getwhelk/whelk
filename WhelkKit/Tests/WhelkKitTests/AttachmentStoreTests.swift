import Foundation
import Testing

@testable import WhelkKit

@Suite("Attachment store")
struct AttachmentStoreTests {

  private func fixtures() throws -> (ConversationStore, AttachmentStore, ConversationID) {
    let db = try WhelkRecord.inMemory()
    let conversations = ConversationStore(record: db)
    let attachments = AttachmentStore(record: db)
    let conversation = try conversations.createConversation()
    return (conversations, attachments, conversation.id)
  }

  private func image(_ bytes: [UInt8], mime: String = "image/png", name: String? = nil)
    -> MessageAttachment
  {
    MessageAttachment(kind: .image, mimeType: mime, filename: name, data: Data(bytes))
  }

  @Test("saved attachments round-trip by message id, in order")
  func roundTrip() throws {
    let (_, store, conv) = try fixtures()
    let mid = MessageID("m1")
    let a = image([1, 2, 3], name: "a.png")
    let b = image([4, 5], mime: "image/jpeg", name: "b.jpg")
    try store.save([a, b], for: mid, in: conv)

    let loaded = try store.attachments(for: mid)
    #expect(loaded.count == 2)
    #expect(loaded[0].data == Data([1, 2, 3]))
    #expect(loaded[0].filename == "a.png")
    #expect(loaded[1].mimeType == "image/jpeg")
  }

  @Test("saving an empty list is a no-op")
  func emptyNoOp() throws {
    let (_, store, conv) = try fixtures()
    try store.save([], for: MessageID("m1"), in: conv)
    #expect(try store.attachments(for: MessageID("m1")).isEmpty)
  }

  @Test("attachmentsByMessage indexes a whole conversation in one read")
  func indexedByMessage() throws {
    let (_, store, conv) = try fixtures()
    try store.save([image([1])], for: MessageID("m1"), in: conv)
    try store.save([image([2]), image([3])], for: MessageID("m2"), in: conv)

    let index = try store.attachmentsByMessage(in: conv)
    #expect(index[MessageID("m1")]?.count == 1)
    #expect(index[MessageID("m2")]?.count == 2)
    #expect(index[MessageID("m3")] == nil)
  }

  @Test("the index carries no bytes, and the metadata is still complete")
  func indexIsMetadataOnly() throws {
    let (_, store, conv) = try fixtures()
    var attachment = image([1, 2, 3, 4])
    attachment.filename = "photo.png"
    try store.save([attachment], for: MessageID("m1"), in: conv)

    let indexed = try #require(try store.attachmentsByMessage(in: conv)[MessageID("m1")]?.first)
    #expect(indexed.data.isEmpty)
    #expect(indexed.id == (try store.attachments(for: MessageID("m1")).first?.id))
    #expect(indexed.kind == attachment.kind)
    #expect(indexed.mimeType == attachment.mimeType)
    #expect(indexed.filename == "photo.png")
  }

  @Test("the bytes are there for whoever asks for them")
  func bytesAreFetchedByID() throws {
    let (_, store, conv) = try fixtures()
    let attachment = image([9, 8, 7])
    try store.save([attachment], for: MessageID("m1"), in: conv)

    let stored = try #require(try store.attachments(for: MessageID("m1")).first)
    #expect(try store.bytes(of: stored.id) == Data([9, 8, 7]))
    #expect(try store.bytes(of: "not-an-attachment") == nil)

    let withBytes = try #require(
      try store.attachmentsWithBytes(in: conv)[MessageID("m1")]?.first
    )
    #expect(withBytes.data == Data([9, 8, 7]))
  }

  @Test("attachments are scoped to their message, not shared across messages")
  func scopedToMessage() throws {
    let (_, store, conv) = try fixtures()
    try store.save([image([1])], for: MessageID("m1"), in: conv)
    #expect(try store.attachments(for: MessageID("m2")).isEmpty)
  }

  @Test("re-saving the same attachment under a new message id doesn't collide")
  func resendUnderNewMessageID() throws {
    let (_, store, conv) = try fixtures()
    let original = image([1, 2, 3], name: "photo.png")
    try store.save([original], for: MessageID("m1"), in: conv)

    try store.save([original], for: MessageID("m2"), in: conv)

    #expect(try store.attachments(for: MessageID("m1")).first?.data == Data([1, 2, 3]))
    #expect(try store.attachments(for: MessageID("m2")).first?.data == Data([1, 2, 3]))
  }

  @Test("deleting the conversation cascades its attachments away")
  func cascadeDelete() throws {
    let (conversations, store, conv) = try fixtures()
    try store.save([image([1])], for: MessageID("m1"), in: conv)
    try conversations.deleteConversation(id: conv)
    #expect(try store.attachments(for: MessageID("m1")).isEmpty)
  }
}
