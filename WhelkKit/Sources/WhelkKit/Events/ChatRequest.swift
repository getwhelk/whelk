import Foundation
import WhelkCore

public struct ChatMessage: Codable, Sendable, Equatable {
  public var role: Role
  public var content: String
  public var attachments: [MessageAttachment]

  public init(role: Role, content: String, attachments: [MessageAttachment] = []) {
    self.role = role
    self.content = content
    self.attachments = attachments
  }

  private enum CodingKeys: String, CodingKey {
    case role, content, attachments
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    role = try container.decode(Role.self, forKey: .role)
    content = try container.decode(String.self, forKey: .content)
    attachments =
      try container.decodeIfPresent([MessageAttachment].self, forKey: .attachments) ?? []
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(role, forKey: .role)
    try container.encode(content, forKey: .content)
    if !attachments.isEmpty {
      try container.encode(attachments, forKey: .attachments)
    }
  }
}

public struct ChatRequest: Sendable, Equatable {
  public var model: String
  public var messages: [ChatMessage]
  public var systemPrompt: String?
  public var temperature: Double?
  public var maxTokens: Int?
  public var reasoningEffort: ReasoningEffort?
  public var assistantMessageID: MessageID

  public init(
    model: String,
    messages: [ChatMessage],
    systemPrompt: String? = nil,
    temperature: Double? = nil,
    maxTokens: Int? = nil,
    reasoningEffort: ReasoningEffort? = nil,
    assistantMessageID: MessageID = .generate()
  ) {
    self.model = model
    self.messages = messages
    self.systemPrompt = systemPrompt
    self.temperature = temperature
    self.maxTokens = maxTokens
    self.reasoningEffort = reasoningEffort
    self.assistantMessageID = assistantMessageID
  }
}
