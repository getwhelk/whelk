import Foundation

public enum ConnectorInspection {
  public struct Call: Sendable, Equatable, Identifiable {
    public var id: ToolCallID
    public var name: String
    public var arguments: String
    public var status: ToolCallStatus?
    public var result: String?
    public var messageID: MessageID

    public var failed: Bool { status == .failed }

    public var argumentPreview: String {
      ConnectorInspection.preview(name: name, arguments: arguments)
    }

    public init(
      id: ToolCallID,
      name: String,
      arguments: String,
      status: ToolCallStatus?,
      result: String?,
      messageID: MessageID
    ) {
      self.id = id
      self.name = name
      self.arguments = arguments
      self.status = status
      self.result = result
      self.messageID = messageID
    }
  }

  public struct Group: Sendable, Equatable, Identifiable {
    public var connectorID: String?
    public var badged: Bool
    public var calls: [Call]

    public var id: String { connectorID ?? Group.localID }
    public static let localID = "__local__"

    public init(connectorID: String?, badged: Bool, calls: [Call]) {
      self.connectorID = connectorID
      self.badged = badged
      self.calls = calls
    }
  }

  static let previewLimit = 60

  private static let commandKeys = ["command", "cmd", "script"]
  private static let pathKeys = ["path", "file", "file_path", "filename", "directory", "dir"]
  private static let genericKeys = ["query", "q", "url", "name", "pattern", "text", "prompt"]

  static func preview(name: String, arguments: String) -> String {
    guard let data = arguments.data(using: .utf8),
      let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    else { return "" }

    let bare = name.split(separator: ".").last.map(String.init) ?? name
    let isShell = ["bash", "sh", "shell", "zsh", "run"].contains(bare.lowercased())
    let ordered =
      isShell
      ? commandKeys + pathKeys + genericKeys
      : pathKeys + commandKeys + genericKeys

    for key in ordered {
      if let value = object[key] as? String, !value.isEmpty {
        return truncated(value.split(separator: "\n").first.map(String.init) ?? value)
      }
    }
    if object.count == 1, let only = object.values.first as? String, !only.isEmpty {
      return truncated(only.split(separator: "\n").first.map(String.init) ?? only)
    }
    return ""
  }

  static func truncated(_ text: String) -> String {
    let collapsed = text.split(separator: " ", omittingEmptySubsequences: true).joined(
      separator: " ")
    guard collapsed.count > previewLimit else { return collapsed }
    let head = collapsed.prefix(previewLimit / 2 - 1)
    let tail = collapsed.suffix(previewLimit / 2 - 1)
    return "\(head)…\(tail)"
  }

  public static func groups(for transcript: TranscriptState) -> [Group] {
    var byConnector: [String: (badged: Bool, calls: [Call])] = [:]
    var lastSeen: [String: Int] = [:]
    var index = 0

    for message in transcript.messages {
      for segment in message.segments {
        guard case .toolCall(let view) = segment else { continue }
        let key = view.source?.connectorID ?? Group.localID
        let call = Call(
          id: view.id,
          name: view.name,
          arguments: view.arguments,
          status: view.status,
          result: view.result,
          messageID: message.id
        )
        if byConnector[key] == nil {
          byConnector[key] = (view.source?.badged ?? false, [])
        }
        byConnector[key]?.calls.append(call)
        lastSeen[key] = index
        index += 1
      }
    }

    return
      byConnector
      .map { key, entry in
        Group(
          connectorID: key == Group.localID ? nil : key,
          badged: entry.badged,
          calls: entry.calls.reversed()
        )
      }
      .sorted { (lastSeen[$0.id] ?? -1) > (lastSeen[$1.id] ?? -1) }
  }
}
