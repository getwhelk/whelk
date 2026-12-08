import Foundation
import WhelkCore

public protocol PiTransport: Sendable {
  func open() async throws -> AsyncStream<String>

  func send(_ line: String) async throws

  func close() async
}

public enum PiTransportError: Error, Sendable, Equatable {
  case connect(String)
  case auth(String)
  case hostKeyMismatch(String)
  case launch(String)
  case dropped(String)

  public func sessionError(messageID: MessageID? = nil) -> SessionError {
    SessionError(
      code: code,
      message: SessionError.sentence(for: reason),
      underlying: detail,
      messageID: messageID,
      messageKey: reason
    )
  }

  private var code: ErrorCode {
    switch self {
    case .connect, .dropped: .network
    case .auth, .hostKeyMismatch: .auth
    case .launch: .server
    }
  }

  private var reason: ErrorReason {
    switch self {
    case .connect: .sshUnreachable
    case .auth: .sshKeyRejected
    case .hostKeyMismatch: .sshHostKeyChanged
    case .launch: .piLaunchFailed
    case .dropped: .sshConnectionDropped
    }
  }

  private var detail: String {
    switch self {
    case .connect(let detail), .auth(let detail), .hostKeyMismatch(let detail),
      .launch(let detail), .dropped(let detail):
      detail
    }
  }
}

extension PiCommand {
  static func permissionResponse(id: String, optionID: String) -> PiCommand {
    piPermissionCommand(id: id, optionId: optionID)
  }

  var jsonLine: String { piCommandLine(command: self) }
}
