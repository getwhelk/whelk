import Foundation

public enum AlertPolicy {

  public struct State: Sendable, Equatable {
    public var pending: PermissionRequestID?
    public var alerted: PermissionRequestID?
    public var isVisible: Bool

    public init(
      pending: PermissionRequestID? = nil,
      alerted: PermissionRequestID? = nil,
      isVisible: Bool = false
    ) {
      self.pending = pending
      self.alerted = alerted
      self.isVisible = isVisible
    }
  }

  public enum Action: Sendable, Equatable {
    case none
    case post(PermissionRequestID)
    case clear(PermissionRequestID)
    case replace(clear: PermissionRequestID, post: PermissionRequestID)
  }

  public static func decide(_ state: State) -> Action {
    switch (state.pending, state.alerted) {
    case (nil, nil):
      return .none

    case (nil, .some(let alerted)):
      return .clear(alerted)

    case (.some(let pending), nil):
      return state.isVisible ? .none : .post(pending)

    case (.some(let pending), .some(let alerted)) where pending != alerted:
      return state.isVisible ? .clear(alerted) : .replace(clear: alerted, post: pending)

    case (.some, .some):
      return .none
    }
  }

  public static func alerted(after action: Action, from previous: PermissionRequestID?)
    -> PermissionRequestID?
  {
    switch action {
    case .none: previous
    case .post(let id): id
    case .clear: nil
    case .replace(_, let post): post
    }
  }
}
