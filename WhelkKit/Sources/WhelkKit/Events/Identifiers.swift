import Foundation

public struct Identifier<Marker>: RawRepresentable, Hashable, Sendable {
  public let rawValue: String

  public init(rawValue: String) {
    self.rawValue = rawValue
  }

  public init(_ rawValue: String) {
    self.init(rawValue: rawValue)
  }

  public static func generate() -> Self {
    Self(rawValue: UUID().uuidString)
  }
}

extension Identifier: Codable {
  public init(from decoder: Decoder) throws {
    self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.singleValueContainer()
    try container.encode(rawValue)
  }
}

extension Identifier: CustomStringConvertible {
  public var description: String { rawValue }
}

extension Identifier: Identifiable {
  public var id: String { rawValue }
}

public enum ConversationMarker {}
public enum MessageMarker {}
public enum ToolCallMarker {}
public enum PermissionRequestMarker {}
public enum PermissionOptionMarker {}
public enum ServerMarker {}
public enum ProjectMarker {}
public enum PresetMarker {}
public enum QueueMarker {}

public typealias ConversationID = Identifier<ConversationMarker>
public typealias MessageID = Identifier<MessageMarker>
public typealias ToolCallID = Identifier<ToolCallMarker>
public typealias PermissionRequestID = Identifier<PermissionRequestMarker>
public typealias PermissionOptionID = Identifier<PermissionOptionMarker>
public typealias ServerID = Identifier<ServerMarker>
public typealias ProjectID = Identifier<ProjectMarker>
public typealias PresetID = Identifier<PresetMarker>
public typealias QueueID = Identifier<QueueMarker>
