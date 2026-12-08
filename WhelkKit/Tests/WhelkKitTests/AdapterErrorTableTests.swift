import Foundation
import Testing

@testable import WhelkKit

@Suite("Adapter error table")
struct AdapterErrorTableTests {
  @Test("a server error body's sentence is surfaced verbatim")
  func serverSentenceIsSurfaced() throws {
    let sentence =
      #"workspace "/x" is not a directory on this machine. Name an existing absolute path."#
    let body = try String(
      data: JSONSerialization.data(withJSONObject: ["error": sentence]),
      encoding: .utf8
    )
    let error = AdapterError.http(status: 400, serverMessage: body)
    #expect(error.messageReason == .serverSaid)
    #expect(error.userMessage == sentence)
    #expect(error.sessionError(messageID: nil).displayMessage == sentence)
  }

  @Test("a non-JSON error body falls back to the status sentence")
  func nonJSONBodyFallsBack() {
    let error = AdapterError.http(status: 400, serverMessage: "<html>bad gateway</html>")
    #expect(error.messageReason == .serverErrorStatus)
    #expect(
      error.userMessage == "The server returned an error (HTTP 400). Check the server's logs.")
  }

  @Test("a one-word auth body keeps the rejected-key copy, which says more")
  func genericAuthKeepsRejectedKey() {
    let error = AdapterError.http(status: 403, serverMessage: #"{"error":"unauthorized"}"#)
    #expect(error.messageReason == .apiKeyRejected)
    #expect(error.messageArguments.isEmpty)
  }

  @Test("an auth refusal the server explained is shown in the server's words")
  func authSentenceIsSurfaced() {
    let said = "this token is not allowed to reach /session. Use the server's own bearer."
    let error = AdapterError.http(status: 403, serverMessage: #"{"error":"\#(said)"}"#)
    #expect(error.messageReason == .serverSaid)
    #expect(error.userMessage == said)
    #expect(error.errorCode == .auth)
  }

  @Test("a 404 the server explained names the fix, not the generic endpoint sentence")
  func notFoundSentenceIsSurfaced() {
    let said =
      "this server is not configured to route inference. Set WHELK_UPSTREAMS to name a serving stack."
    let error = AdapterError.http(status: 404, serverMessage: #"{"error":"\#(said)"}"#)
    #expect(error.messageReason == .serverSaid)
    #expect(error.userMessage == said)
  }

  @Test("a bare sentence an adapter already lifted out of the body is not lost")
  func bareSentenceIsSurfaced() {
    // OpenAICompatAdapter decodes the envelope and hands over the sentence
    // alone. Re-parsing that as JSON used to fail, and the sentence fell to
    // "check the server's logs".
    let said =
      #"workspace "/x" is not a directory on this machine. Name an existing absolute path."#
    let error = AdapterError.http(status: 400, serverMessage: said)
    #expect(error.messageReason == .serverSaid)
    #expect(error.userMessage == said)
  }

  @Test("the OpenAI error envelope is read for its message")
  func nestedEnvelopeIsRead() {
    let body = #"{"error":{"message":"model qwen3 is not loaded.","type":"invalid_request_error"}}"#
    let error = AdapterError.http(status: 400, serverMessage: body)
    #expect(error.userMessage == "model qwen3 is not loaded.")
  }

  @Test("a broken JSON body is not mistaken for a sentence")
  func brokenJSONFallsBack() {
    let error = AdapterError.http(status: 500, serverMessage: #"{"error": "half a"#)
    #expect(error.messageReason == .serverErrorStatus)
  }

  @Test("an armed send the server refused shows the server's sentence")
  func sendFailureRendersARefusal() {
    let said = "no such session. It may have been torn down."
    let failure = WhelkHubAdapter.sendFailure(
      underlying: AdapterError.http(status: 404, serverMessage: #"{"error":"\#(said)"}"#))
    #expect(failure.displayMessage == said)
    #expect(failure.code == .server)
  }

  @Test("an armed send that never reached the server keeps the retry copy")
  func sendFailureKeepsRetryCopyForNetwork() {
    let failure = WhelkHubAdapter.sendFailure(
      underlying: AdapterError.network(.cannotConnectToHost, description: "refused"))
    #expect(failure.code == .network)
    #expect(failure.displayMessage.contains("still uses the server"))
  }

  @Test("a hub seat refusal persists a reason, not the server's sentence")
  func hubSeatRefusalPersistsAReason() {
    let seat = AdapterError.serverRefused(
      said: "reaching a session needs a team seat. Accept a seat.")
    #expect(seat.messageReason == .seatRequired)
    #expect(seat.messageArguments.isEmpty)
    #expect(seat.userMessage.contains("need a seat"))
    #expect(seat.errorCode == .auth)
  }

  @Test("a whitespace-only server sentence falls back to the status")
  func blankServerSentenceFallsBack() {
    let error = AdapterError.http(status: 400, serverMessage: #"{"error":"   "}"#)
    #expect(error.messageReason == .serverErrorStatus)
  }

  @Test("an overlong server sentence is bounded before it is persisted")
  func overlongServerSentenceIsCapped() throws {
    let long = String(repeating: "x", count: 500)
    let body = try String(
      data: JSONSerialization.data(withJSONObject: ["error": long]),
      encoding: .utf8
    )
    let error = AdapterError.http(status: 400, serverMessage: body)
    let said = error.messageArguments["said"]
    #expect(said != nil)
    #expect((said?.count ?? 0) <= 201)
    #expect(said?.hasSuffix("…") == true)
  }

  @Test("every reason an adapter error produces renders a sentence")
  func everyProducedReasonRenders() {
    let errors: [AdapterError] = [
      .invalidBaseURL("nonsense"),
      .http(status: 401, serverMessage: nil),
      .http(status: 404, serverMessage: nil),
      .http(status: 503, serverMessage: nil),
      .http(status: 400, serverMessage: #"{"error":"workspace is not a directory."}"#),
      .network(.timedOut, description: "d"),
      .network(.networkConnectionLost, description: "d"),
      .network(.appTransportSecurityRequiresSecureConnection, description: "d"),
      .network(.cannotFindHost, description: "d"),
      .notSpeakingSSE,
      .frameTooLarge,
      .connectivityTimeout(seconds: 30),
      .cleartextToPublicHost,
      .ambiguousHostLiteral,
      .agentUnreachable(address: "h:1", seconds: 5, reason: .refused),
      .agentUnreachable(address: "h:1", seconds: 5, reason: .unknownHost),
      .agentUnreachable(address: "h:1", seconds: 5, reason: .timedOut),
      .agentUnreachable(address: "h:1", seconds: 5, reason: .noNetwork),
      .protocolMismatch(address: "h:1", hub: nil, client: 1),
      .protocolMismatch(address: "h:1", hub: 0, client: 1),
      .protocolMismatch(address: "h:1", hub: 2, client: 1),
      .agentAnsweredWithoutSession,
    ]
    for error in errors {
      let rendered = SessionError.sentence(
        for: error.messageReason,
        arguments: error.messageArguments
      )
      #expect(rendered != nil, "no sentence for \(error.messageReason)")
      #expect(error.sessionError(messageID: nil).displayMessage == error.userMessage)
    }
  }

  @Test("a 403 that names a seat is a seat refusal, and any other 403 keeps the server's words")
  func hubRefusalReadsTheSentence() {
    let seat = WhelkHubAdapter.refusalError(
      status: 403, message: #"{"error":"This conversation needs a seat."}"#)
    #expect(seat == .serverRefused(said: "This conversation needs a seat."))
    #expect(seat.messageReason == .seatRequired)

    let policy = WhelkHubAdapter.refusalError(
      status: 403, message: #"{"error":"That model is not on the roster."}"#)
    #expect(policy.messageReason == .serverSaid)
    #expect(policy.userMessage == "That model is not on the roster.")
  }
}
