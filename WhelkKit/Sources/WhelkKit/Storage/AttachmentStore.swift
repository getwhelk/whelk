import Foundation

public final class AttachmentStore: Sendable {
  private let record: WhelkRecord

  public init(record: WhelkRecord) {
    self.record = record
  }

  public func save(
    _ attachments: [MessageAttachment],
    for messageID: MessageID,
    in conversationID: ConversationID
  ) throws {
    guard !attachments.isEmpty else { return }
    let now = Date().recordMillis
    try record.store.addAttachments(
      attachments: attachments.map { attachment in
        AttachmentRow(
          id: UUID().uuidString,
          conversationId: conversationID.rawValue,
          messageId: messageID.rawValue,
          kind: attachment.kind.rawValue,
          mimeType: attachment.mimeType,
          filename: attachment.filename,
          data: attachment.data,
          createdAt: now
        )
      })
  }

  public func attachments(for messageID: MessageID) throws -> [MessageAttachment] {
    try record.store.attachmentsForMessage(conversationId: nil, messageId: messageID.rawValue)
      .map { $0.attachment(unknownKind: .pdf) }
  }

  public func attachmentsByMessage(
    in conversationID: ConversationID
  ) throws -> [MessageID: [MessageAttachment]] {
    try grouped(
      record.store.attachmentsIn(conversationId: conversationID.rawValue, withBytes: false),
      unknownKind: .text)
  }

  public func bytes(of attachmentID: String) throws -> Data? {
    try record.store.attachmentBytes(id: attachmentID)
  }

  public func attachmentsWithBytes(
    in conversationID: ConversationID
  ) throws -> [MessageID: [MessageAttachment]] {
    try grouped(
      record.store.attachmentsIn(conversationId: conversationID.rawValue, withBytes: true),
      unknownKind: .pdf)
  }

  private func grouped(
    _ rows: [AttachmentRow], unknownKind: MessageAttachment.Kind
  ) -> [MessageID: [MessageAttachment]] {
    Dictionary(grouping: rows, by: { MessageID($0.messageId) })
      .mapValues { $0.map { $0.attachment(unknownKind: unknownKind) } }
  }
}

extension AttachmentRow {
  fileprivate func attachment(unknownKind: MessageAttachment.Kind) -> MessageAttachment {
    MessageAttachment(
      id: id,
      kind: MessageAttachment.Kind(rawValue: kind) ?? unknownKind,
      mimeType: mimeType,
      filename: filename,
      data: data
    )
  }
}
