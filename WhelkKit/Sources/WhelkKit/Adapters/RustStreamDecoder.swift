import Foundation
import WhelkCore

enum StreamOutcome: String {
  case completed
  case cancelled
  case failed
}

final class RustStreamDecoder {
  private let object: any RustDecoderObject
  private let decoder = JSONDecoder()

  init(_ object: any RustDecoderObject) {
    self.object = object
  }

  func push(_ bytes: [UInt8]) -> [SessionEvent] {
    events(object.push(bytes: Data(bytes)))
  }
  func finishInput() -> [SessionEvent] {
    events(object.finishInput())
  }
  func finishTurn(_ outcome: StreamOutcome) -> [SessionEvent] {
    events(object.finish(outcome: outcome.rawValue))
  }
  var decodedChunks: Int { Int(object.decodedChunks()) }
  var sawDone: Bool { object.sawDone() }
  var sawFinishReason: Bool { object.sawFinishReason() }
  var errorMessageID: MessageID? { object.errorMessageId().map(MessageID.init(rawValue:)) }

  func events(_ lines: [String]) -> [SessionEvent] {
    lines.map { line in
      guard let data = line.data(using: .utf8),
        let event = try? decoder.decode(SessionEvent.self, from: data)
      else {
        return .error(
          .undecodable(
            underlying: "whelk-core stream line failed to decode: \(line)",
            messageID: errorMessageID
          ))
      }
      return event
    }
  }
}

protocol RustDecoderObject: AnyObject {
  func push(bytes: Data) -> [String]
  func finishInput() -> [String]
  func finish(outcome: String) -> [String]
  func decodedChunks() -> UInt32
  func sawDone() -> Bool
  func sawFinishReason() -> Bool
  func errorMessageId() -> String?
  func endOfStream() -> [String]
  func answerGone() -> [String]
  func fail(failure: ChatFailure, attempts: UInt32) -> [String]
}

extension ChatStreamDecoder: RustDecoderObject {}
extension AnthropicStreamDecoder: RustDecoderObject {}
