import Foundation
import WhelkKit

extension RouterTask: CaseIterable, Identifiable {
  public static var allCases: [RouterTask] { routerTasks() }

  public var id: String { routerTaskKey(task: self) }

  public var displayName: String {
    switch self {
    case .general:
      String(
        localized: "General",
        comment: "Task category for everyday chat, shown in the new-chat menu and settings."
      )
    case .code:
      String(
        localized: "Code",
        comment: "Task category for programming work, shown in the new-chat menu and settings."
      )
    case .research:
      String(
        localized: "Research",
        comment: "Task category for research work, shown in the new-chat menu and settings."
      )
    }
  }

  public var symbolName: String {
    switch self {
    case .general: "bubble.left.and.text.bubble.right"
    case .code: "chevron.left.forwardslash.chevron.right"
    case .research: "book"
    }
  }
}

extension ServerConfig {
  var rosterServer: RosterServer {
    RosterServer(
      id: id.rawValue,
      kind: kind.rawValue,
      modelIds: cachedModels.map(\.id),
      defaultModel: defaultModel
    )
  }
}

public enum ModelRouter {
  public static func preferredServer(among servers: [ServerConfig]) -> ServerConfig? {
    automaticServer(rows: servers.map { RosterRow(id: $0.id.rawValue, kind: $0.kind.rawValue) })
      .flatMap { id in servers.first { $0.id.rawValue == id } }
  }

  public static func serverRoute(
    task: RouterTask, servers: [ServerConfig]
  ) -> (serverID: ServerID, model: String)? {
    guard let hub = ServerStore.defaultServer(among: servers), hub.kind == .whelkHub else {
      return nil
    }
    return (hub.id, serverRouteModel(task: task))
  }
}
