import Foundation
import Testing

@testable import WhelkKit

@Suite("Each adapter failure classifies as the shared fixture says")
struct ClientFailureFixtureTests {
  private func cases(_ key: String) throws -> [[String: Any]] {
    let url = try #require(
      Bundle.module.url(
        forResource: "client-failures", withExtension: "json", subdirectory: "Fixtures/wire"))
    let fixture = try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    return try #require(fixture[key] as? [[String: Any]])
  }

  private func adapterError(_ failure: [String: Any]) -> AdapterError? {
    guard let (kind, raw) = failure.first, let fields = raw as? [String: Any] else { return nil }
    let address = fields["address"] as? String ?? ""
    switch kind {
    case "chat":
      guard let http = fields["http"] as? [String: Any] else { return nil }
      return .http(status: http["status"] as! Int, serverMessage: http["body"] as? String)
    case "not_speaking_sse": return .notSpeakingSSE
    case "frame_too_large": return .frameTooLarge
    case "server_answer_unreadable": return .serverAnswerUnreadable
    case "cleartext_to_public_host": return .cleartextToPublicHost
    case "ambiguous_host_literal": return .ambiguousHostLiteral
    case "agent_unreachable":
      let reasons: [String: AdapterError.UnreachableReason] = [
        "refused": .refused, "unknown_host": .unknownHost, "timed_out": .timedOut,
        "no_network": .noNetwork,
      ]
      return .agentUnreachable(
        address: address, seconds: fields["seconds"] as! Int,
        reason: reasons[fields["cause"] as! String]!)
    case "agent_answered_without_session": return .agentAnsweredWithoutSession
    case "protocol_mismatch":
      return .protocolMismatch(
        address: address, hub: fields["hub"] as? Int, client: fields["client"] as! Int)
    case "server_refused": return .serverRefused(said: fields["said"] as! String)
    default: return nil
    }
  }

  @Test("every failure Apple can raise maps to the fixture's reason, arguments and code")
  func everyFailureClassifies() throws {
    let failures = try cases("failures")
    #expect(failures.count == 17)
    let apple = failures.compactMap { failure -> (AdapterError, [String: Any])? in
      guard let error = adapterError(failure["failure"] as! [String: Any]) else { return nil }
      return (error, failure["expected"] as! [String: Any])
    }
    #expect(apple.count == 15, "rate limiting reaches Apple through the chat wire")
    for (error, expected) in apple {
      let got = error.sessionError(messageID: MessageID("a-1"))
      #expect(got.code.rawValue == expected["code"] as? String, "\(error)")
      #expect(got.messageKey?.rawValue == expected["message_key"] as? String, "\(error)")
      #expect(got.underlying == expected["underlying"] as? String, "\(error)")
      #expect(got.messageArgs == expected["message_args"] as? [String: String], "\(error)")
      #expect(got.messageID == MessageID("a-1"))
    }
  }

  @Test("each failure keeps its classification through the core and back")
  func everyFailureRoundTrips() throws {
    let errors = try cases("failures").compactMap {
      adapterError($0["failure"] as! [String: Any])
    }
    #expect(errors.count == 15)
    for error in errors {
      let want = error.sessionError(messageID: MessageID("a-1"))
      let got = AdapterError(error.clientFailure).sessionError(messageID: MessageID("a-1"))
      #expect(got.code == want.code, "\(error)")
      #expect(got.messageKey == want.messageKey, "\(error)")
      #expect(got.messageArgs == want.messageArgs, "\(error)")
    }
  }

  @Test("the server sentence reads each shape a server answers in")
  func serverSentences() throws {
    for item in try cases("server_sentences") {
      #expect(
        AdapterError.serverSentence(in: item["body"] as? String) == item["said"] as? String,
        "\(item["body"] ?? "")")
    }
  }
}
