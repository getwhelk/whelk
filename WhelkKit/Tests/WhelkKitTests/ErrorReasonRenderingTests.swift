import Foundation
import Testing

@testable import WhelkKit

@Suite("Error reason rendering")
struct ErrorReasonRenderingTests {
  @Test("a reason renders instead of the stored sentence")
  func reasonWins() {
    let error = SessionError(
      code: .decode,
      message: "Der Server hat einen zu grossen Rahmen gesendet.",
      messageKey: .frameTooLarge,
      messageArgs: ["megabytes": "8"]
    )
    #expect(error.displayMessage.contains("8 MB"))
    #expect(error.displayMessage != error.message)
  }

  @Test("a no-model reason names its server and tells the reader what to do")
  func noModelKnownNamesTheServer() {
    let error = SessionError(
      code: .unknown,
      message: "the writer's fallback sentence",
      messageKey: .noModelKnown,
      messageArgs: ["server": "mac-studio"]
    )
    #expect(error.displayMessage.contains("mac-studio"))
    #expect(error.displayMessage.contains("Choose a model"))
    #expect(error.displayMessage != error.message)
    #expect(error.displayMessage.contains("—") == false)
    #expect(SessionError.sentence(for: .noModelKnown, arguments: [:]) == nil)
  }

  @Test("no reason falls back to the stored sentence")
  func noReasonFallsBack() {
    let error = SessionError(code: .network, message: "Can't reach your server.")
    #expect(error.displayMessage == "Can't reach your server.")
  }

  @Test("an unknown reason falls back rather than rendering nothing")
  func unknownReasonFallsBack() throws {
    let line =
      #"{"code":"server","message":"Something the future said.","message_key":"a_reason_from_a_newer_build"}"#
    let error = try JSONDecoder().decode(SessionError.self, from: Data(line.utf8))
    #expect(error.messageKey == .unknown)
    #expect(error.displayMessage == "Something the future said.")
  }

  @Test("a missing argument falls back to the stored sentence")
  func missingArgumentFallsBack() {
    let error = SessionError(
      code: .server,
      message: "The server returned an error (HTTP 503).",
      messageKey: .serverErrorStatus,
      messageArgs: nil
    )
    #expect(error.displayMessage == "The server returned an error (HTTP 503).")
    #expect(SessionError.sentence(for: .serverErrorStatus, arguments: [:]) == nil)
  }
}

@Suite("Error reason vocabulary")
struct ErrorReasonVocabularyTests {
  private func wire(_ reason: ErrorReason) -> String? {
    switch reason {
    case .invalidBaseURL: return "invalid_base_url"
    case .apiKeyRejected: return "api_key_rejected"
    case .noChatEndpoint: return "no_chat_endpoint"
    case .serverErrorStatus: return "server_error_status"
    case .modelSlowToRespond: return "model_slow_to_respond"
    case .connectionDropped: return "connection_dropped"
    case .transportSecurityBlocked: return "transport_security_blocked"
    case .serverUnreachable: return "server_unreachable"
    case .notAChatStream: return "not_a_chat_stream"
    case .frameTooLarge: return "frame_too_large"
    case .noNetworkPath: return "no_network_path"
    case .cleartextToPublicHost: return "cleartext_to_public_host"
    case .ambiguousHostLiteral: return "ambiguous_host_literal"
    case .agentRefused: return "agent_refused"
    case .agentUnknownHost: return "agent_unknown_host"
    case .agentTimedOut: return "agent_timed_out"
    case .agentNoNetwork: return "agent_no_network"
    case .protocolHubBehind: return "protocol_hub_behind"
    case .protocolHubUnknownVersion: return "protocol_hub_unknown_version"
    case .protocolClientBehind: return "protocol_client_behind"
    case .rateLimited: return "rate_limited"
    case .rateLimitedUntil: return "rate_limited_until"
    case .turnCutOff: return "turn_cut_off"
    case .turnNeverStarted: return "turn_never_started"
    case .streamUnreadable: return "stream_unreadable"
    case .onDeviceInterrupted: return "on_device_interrupted"
    case .onDeviceUnavailable: return "on_device_unavailable"
    case .noServer: return "no_server"
    case .onDeviceNotDownloaded: return "on_device_not_downloaded"
    case .onDeviceTooLong: return "on_device_too_long"
    case .agentReportedError: return "agent_reported_error"
    case .agentServerReportedError: return "agent_server_reported_error"
    case .cloudModelReportedError: return "cloud_model_reported_error"
    case .agentAnsweredWithoutSession: return "agent_answered_without_session"
    case .serverFailedUnclassified: return "server_failed_unclassified"
    case .cloudFailedUnclassified: return "cloud_failed_unclassified"
    case .agentFailedUnclassified: return "agent_failed_unclassified"
    case .serverSaid: return "server_said"
    case .seatRequired: return "seat_required"
    case .serverAnswerUnreadable: return "server_answer_unreadable"
    case .armedTailStopped: return "armed_tail_stopped"
    case .answerGone: return "answer_gone"
    case .upstreamRetrying: return "upstream_retrying"
    case .agentSendFailed: return "agent_send_failed"
    case .agentAnswerFailed: return "agent_answer_failed"
    case .agentMissingBackend: return "agent_missing_backend"
    case .recordWriteRefused: return "record_write_refused"
    case .sshUnreachable: return "ssh_unreachable"
    case .sshKeyRejected: return "ssh_key_rejected"
    case .sshHostKeyChanged: return "ssh_host_key_changed"
    case .piLaunchFailed: return "pi_launch_failed"
    case .sshConnectionDropped: return "ssh_connection_dropped"
    case .noModelKnown: return "no_model_known"
    case .connectorOff: return "connector_off"
    case .unknown: return nil
    }
  }

  private var listed: [String] {
    get throws {
      let url = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .appendingPathComponent("Fixtures/wire/error-reasons.txt")
      return try String(contentsOf: url, encoding: .utf8)
        .split(separator: "\n", omittingEmptySubsequences: false)
        .map { $0.trimmingCharacters(in: .whitespaces) }
        .filter { !$0.isEmpty && !$0.hasPrefix("#") }
    }
  }

  @Test("every listed reason decodes here, and re-encodes to the same spelling")
  func listedReasonsAreKnown() throws {
    for value in try listed {
      let reason = ErrorReason(rawValue: value)
      #expect(reason != nil, "\(value) is in the shared file and this build does not know it")
      #expect(wire(reason ?? .unknown) == value, "\(value) re-encodes differently here")
    }
  }

  @Test("the shared file lists every reason this build knows")
  func nothingIsMissingFromTheFile() throws {
    #expect(try listed.count == 54, "the shared reason list changed; update every client with it")
  }

  @Test("each pi transport failure stores its reason, and the reason renders its sentence")
  func piTransportFailuresCarryReasons() {
    let cases: [(PiTransportError, ErrorReason)] = [
      (.connect("d"), .sshUnreachable),
      (.auth("d"), .sshKeyRejected),
      (.hostKeyMismatch("d"), .sshHostKeyChanged),
      (.launch("d"), .piLaunchFailed),
      (.dropped("d"), .sshConnectionDropped),
    ]
    for (failure, reason) in cases {
      let error = failure.sessionError()
      #expect(error.messageKey == reason)
      #expect(error.underlying == "d")
      #expect(error.displayMessage == SessionError.sentence(for: reason))
    }
  }

  @Test("the argument-free reasons all render a sentence")
  func argumentFreeReasonsRender() {
    for reason: ErrorReason in [
      .streamUnreadable, .onDeviceInterrupted, .onDeviceUnavailable,
      .agentReportedError, .agentServerReportedError, .cloudModelReportedError,
      .serverFailedUnclassified, .cloudFailedUnclassified, .agentFailedUnclassified,
      .agentSendFailed, .agentAnswerFailed, .agentMissingBackend, .recordWriteRefused,
      .sshUnreachable, .sshKeyRejected, .sshHostKeyChanged, .piLaunchFailed, .sshConnectionDropped,
    ] {
      let sentence = SessionError.sentence(for: reason, arguments: [:])
      #expect(sentence?.isEmpty == false, "\(reason) rendered nothing")
      #expect(sentence?.contains("—") == false, "no em dashes in user-visible copy")
    }
  }

  @Test("a retry notice names the wait and the attempt")
  func upstreamRetryingRenders() {
    let error = SessionError(
      code: .network,
      message: "the writer's sentence",
      messageKey: .upstreamRetrying,
      messageArgs: ["seconds": "2", "attempt": "3", "attempts": "4"]
    )
    #expect(
      error.displayMessage
        == "The model server did not answer. Trying again in 2 s (attempt 3 of 4).")
    #expect(SessionError.sentence(for: .upstreamRetrying, arguments: ["seconds": "2"]) == nil)
  }

  @Test("a stopped armed tail names its reason and offers to reattach")
  func armedTailStoppedRenders() {
    let byReason = ["hub_unreachable", "writes_failing", "undecodable_frame"].map { reason in
      SessionError(
        code: .network,
        message: "the tail stopped",
        messageKey: .armedTailStopped,
        messageArgs: ["reason": reason]
      ).displayMessage
    }
    #expect(byReason[0].contains("Open it again"), "the unreachable stop offers to reconnect")
    #expect(Set(byReason).count == 3, "each of the three reasons reads differently")
    for sentence in byReason {
      #expect(sentence != "the tail stopped", "the reason wins over the stored fallback")
      #expect(sentence.contains("—") == false, "no em dashes in user-visible copy")
    }
    #expect(
      SessionError.sentence(for: .armedTailStopped, arguments: [:]) == nil,
      "a missing reason yields nothing rather than a half-formed sentence"
    )
    #expect(
      SessionError.sentence(for: .armedTailStopped, arguments: ["reason": "a_future_reason"])
        == nil,
      "a reason a newer build wrote yields nothing rather than guessing"
    )
  }
}
