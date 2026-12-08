import Foundation

public struct Artifact: Sendable, Equatable, Identifiable {
  public var conversationID: ConversationID
  public var messageID: MessageID
  public var index: Int
  public var title: String
  public var html: String
  public var createdAt: Date

  public var id: String { "\(conversationID.rawValue)\u{1F}\(messageID.rawValue)\u{1F}\(index)" }

  public init(
    conversationID: ConversationID,
    messageID: MessageID,
    index: Int,
    title: String,
    html: String,
    createdAt: Date
  ) {
    self.conversationID = conversationID
    self.messageID = messageID
    self.index = index
    self.title = title
    self.html = html
    self.createdAt = createdAt
  }
}
