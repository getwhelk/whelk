import Foundation

public enum TurnState: Sendable, Equatable {
  case idle
  case accepted(model: String?)
  case streaming
  case parked

  public var isRunning: Bool { self != .idle }
}

/// The one canonical answer to what the live turn is doing. The core derives
/// it in the fold. A client reads it in place of is_streaming, turn_state, and
/// the hand-written idle predicate. `pendingPermission` and `turnError` carry
/// the payload a client needs to draw the card.
public enum SessionPhase: Codable, Sendable, Equatable {
  case idle
  case accepted(model: String?)
  case streaming
  case awaitingApproval
  case failed

  /// The turn is in flight: accepted, generating, or parked on a card.
  public var isRunning: Bool {
    switch self {
    case .accepted, .streaming, .awaitingApproval: return true
    case .idle, .failed: return false
    }
  }

  public var isIdle: Bool { self == .idle }

  public var isStreaming: Bool { self == .streaming }

  public var awaitsApproval: Bool { self == .awaitingApproval }

  public var acceptedModel: String? {
    if case .accepted(let model) = self { return model }
    return nil
  }

  private enum CodingKeys: String, CodingKey {
    case state
    case model
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    switch try container.decode(String.self, forKey: .state) {
    case "idle": self = .idle
    case "accepted":
      self = .accepted(model: try container.decodeIfPresent(String.self, forKey: .model))
    case "streaming": self = .streaming
    case "awaiting_approval": self = .awaitingApproval
    case "failed": self = .failed
    default: self = .idle
    }
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    switch self {
    case .idle: try container.encode("idle", forKey: .state)
    case .accepted(let model):
      try container.encode("accepted", forKey: .state)
      try container.encodeIfPresent(model, forKey: .model)
    case .streaming: try container.encode("streaming", forKey: .state)
    case .awaitingApproval: try container.encode("awaiting_approval", forKey: .state)
    case .failed: try container.encode("failed", forKey: .state)
    }
  }
}
