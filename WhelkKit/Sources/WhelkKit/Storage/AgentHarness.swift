import Foundation

public enum AgentHarness: String, Codable, Sendable, CaseIterable {
  case opencode
  case pi
  case whelkHub = "whelk_daemon"
  case acpDsh = "acp_dsh"

  public init?(kind: ServerKind) {
    switch kind {
    case .opencode: self = .opencode
    case .pi: self = .pi
    case .whelkHub: self = .whelkHub
    case .acpDsh: self = .acpDsh
    case .openAICompat, .anthropic, .onDevice: return nil
    }
  }

  public var serverKind: ServerKind {
    switch self {
    case .opencode: .opencode
    case .pi: .pi
    case .whelkHub: .whelkHub
    case .acpDsh: .acpDsh
    }
  }
}
