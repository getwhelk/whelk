import Foundation

public struct ChatResumeCursor: Sendable {
  public enum Decision: Sendable, Equatable {
    case reconnect(path: String, attempt: Int, afterMillis: UInt64)
    case giveUp
  }

  public static let turnHeader = "X-Whelk-Turn"
  public static let resumableHeader = "X-Whelk-Resumable"
  public static let backoffMillis: [UInt64] = [
    500, 1_000, 2_000, 4_000, 8_000, 15_000, 15_000, 15_000,
  ]
  public static let queuedFor: Duration = .seconds(300)

  public let turn: String
  public private(set) var cursor: UInt64 = 0
  private var attempts = 0
  private var resumedEmpty = false

  public init(turn: String) {
    self.turn = turn
  }

  public static func isValidTurn(_ turn: String) -> Bool {
    !turn.isEmpty && turn.utf8.count <= 128
      && turn.utf8.allSatisfy { byte in
        (byte >= 0x30 && byte <= 0x39) || (byte >= 0x41 && byte <= 0x5A)
          || (byte >= 0x61 && byte <= 0x7A) || byte == 0x2D || byte == 0x5F
      }
  }

  public static func offered(by response: URLResponse, turn: String) -> Bool {
    (response as? HTTPURLResponse)?.value(forHTTPHeaderField: resumableHeader) == "1"
      && isValidTurn(turn)
  }

  public mutating func received(_ bytes: UInt64) {
    cursor += bytes
    if bytes > 0 {
      attempts = 0
      resumedEmpty = false
    }
  }

  public mutating func dropped(endedCleanly: Bool) -> Decision {
    if endedCleanly && resumedEmpty { return .giveUp }
    guard attempts < Self.backoffMillis.count else { return .giveUp }
    let wait = Self.backoffMillis[attempts]
    attempts += 1
    resumedEmpty = true
    return .reconnect(
      path: "chat/turns/\(turn)?since=\(cursor)", attempt: attempts, afterMillis: wait)
  }
}
