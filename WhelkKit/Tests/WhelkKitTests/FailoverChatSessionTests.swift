import Foundation
import Testing

@testable import WhelkKit

private struct ScriptedSession: ChatSession {
  var events: [SessionEvent]
  var record: (@Sendable (String) -> Void)?

  func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    record?(request.model)
    return AsyncStream { continuation in
      for event in events { continuation.yield(event) }
      continuation.finish()
    }
  }
}

private func unreachable(_ id: MessageID) -> [SessionEvent] {
  [
    .error(
      SessionError(
        code: .network,
        message: "Can't reach your server — is it running, and is your VPN connected?",
        messageID: id
      )),
    .done(Done()),
  ]
}

private func answered(_ id: MessageID, model: String, text: String) -> [SessionEvent] {
  [
    .messageStart(MessageStart(messageID: id, role: .assistant, model: model)),
    .messageDelta(MessageDelta(messageID: id, channel: .text, text: text)),
    .messageEnd(MessageEnd(messageID: id, stopReason: .natural)),
    .done(Done()),
  ]
}

private func candidate(
  _ name: String,
  model: String,
  events: [SessionEvent],
  record: (@Sendable (String) -> Void)? = nil
) -> FailoverChatSession.Candidate {
  FailoverChatSession.Candidate(
    serverID: ServerID(name),
    serverName: name,
    model: model,
    session: ScriptedSession(events: events, record: record)
  )
}

private func drain(_ session: FailoverChatSession, _ request: ChatRequest) async -> [SessionEvent] {
  var collected: [SessionEvent] = []
  for await event in session.stream(request) { collected.append(event) }
  return collected
}

@Suite("Failover across servers")
struct FailoverChatSessionTests {

  private func request() -> ChatRequest {
    ChatRequest(model: "preferred-model", messages: [ChatMessage(role: .user, content: "hi")])
  }

  @Test("an unreachable server is skipped and leaves nothing in the log")
  func skipsUnreachable() async {
    let req = request()
    let session = FailoverChatSession(candidates: [
      candidate("mac-studio", model: "a", events: unreachable(req.assistantMessageID)),
      candidate(
        "mac-mini", model: "b", events: answered(req.assistantMessageID, model: "b", text: "hello")),
    ])

    let events = await drain(session, req)

    #expect(events.count == 4)
    guard case .messageStart(let start) = events[0] else {
      Issue.record("expected messageStart first, got \(events[0])")
      return
    }
    #expect(start.server == "mac-mini")
    #expect(!events.contains { if case .error = $0 { return true } else { return false } })
  }

  @Test("an unavailable on-device candidate mid-list doesn't clobber a healthy fallback")
  func skipsUnavailableOnDeviceMidList() async {
    let req = request()
    let session = FailoverChatSession(candidates: [
      candidate("mac-studio", model: "a", events: unreachable(req.assistantMessageID)),
      candidate("on-device", model: "apple-on-device", events: unreachable(req.assistantMessageID)),
      candidate(
        "mac-mini", model: "b", events: answered(req.assistantMessageID, model: "b", text: "hello")),
    ])

    let events = await drain(session, req)

    #expect(events.count == 4)
    guard case .messageStart(let start) = events[0] else {
      Issue.record("expected messageStart first, got \(events[0])")
      return
    }
    #expect(start.server == "mac-mini")
    #expect(!events.contains { if case .error = $0 { return true } else { return false } })
  }

  @Test("each server is asked for its own model")
  func retargetsModelPerServer() async {
    let req = request()
    let asked = Mutex<[String]>([])
    let session = FailoverChatSession(candidates: [
      candidate("first", model: "model-a", events: unreachable(req.assistantMessageID)) {
        asked.append($0)
      },
      candidate(
        "second", model: "model-b",
        events: answered(req.assistantMessageID, model: "model-b", text: "x")
      ) { asked.append($0) },
    ])

    _ = await drain(session, req)

    #expect(asked.value == ["model-a", "model-b"])
  }

  @Test("the last server's error is surfaced when everything is unreachable")
  func surfacesFinalError() async {
    let req = request()
    let session = FailoverChatSession(candidates: [
      candidate("first", model: "a", events: unreachable(req.assistantMessageID)),
      candidate("second", model: "b", events: unreachable(req.assistantMessageID)),
    ])

    let events = await drain(session, req)

    #expect(events.count == 2)
    guard case .error(let error) = events[0] else {
      Issue.record("expected an error, got \(events[0])")
      return
    }
    #expect(error.code == .network)
    #expect(events.last.map { if case .done = $0 { return true } else { return false } } == true)
  }

  @Test("a server that answered is not failed over", arguments: [ErrorCode.auth, .server, .decode])
  func doesNotFailOverOnAnsweredErrors(code: ErrorCode) async {
    let req = request()
    let refusal: [SessionEvent] = [
      .error(SessionError(code: code, message: "nope", messageID: req.assistantMessageID)),
      .done(Done()),
    ]
    let secondWasTried = Mutex(false)
    let session = FailoverChatSession(candidates: [
      candidate("first", model: "a", events: refusal),
      candidate(
        "second", model: "b", events: answered(req.assistantMessageID, model: "b", text: "x")
      ) { _ in
        secondWasTried.set(true)
      },
    ])

    let events = await drain(session, req)

    #expect(secondWasTried.value == false)
    #expect(events.count == 2)
  }

  @Test("once content streams, a later failure stays with that server")
  func committedServerOwnsFailure() async {
    let req = request()
    let dropped: [SessionEvent] = [
      .messageStart(MessageStart(messageID: req.assistantMessageID, role: .assistant, model: "a")),
      .messageDelta(MessageDelta(messageID: req.assistantMessageID, channel: .text, text: "half")),
      .error(SessionError(code: .network, message: "dropped", messageID: req.assistantMessageID)),
      .done(Done()),
    ]
    let secondWasTried = Mutex(false)
    let session = FailoverChatSession(candidates: [
      candidate("first", model: "a", events: dropped),
      candidate(
        "second", model: "b", events: answered(req.assistantMessageID, model: "b", text: "x")
      ) { _ in
        secondWasTried.set(true)
      },
    ])

    let events = await drain(session, req)

    #expect(secondWasTried.value == false)
    #expect(events.count == 4)
  }

  @Test("callbacks report the skip and the commit")
  func reportsSkipAndCommit() async {
    let req = request()
    let skipped = Mutex<[String]>([])
    let committed = Mutex<[String]>([])
    let session = FailoverChatSession(
      candidates: [
        candidate("first", model: "a", events: unreachable(req.assistantMessageID)),
        candidate(
          "second", model: "b", events: answered(req.assistantMessageID, model: "b", text: "x")),
      ],
      onUnreachable: { skipped.append($0.rawValue) },
      onCommitted: { candidate, afterSkipping in
        committed.append("\(candidate.serverName)/\(afterSkipping)")
      }
    )

    _ = await drain(session, req)

    #expect(skipped.value == ["first"])
    #expect(committed.value == ["second/1"])
  }

  @Test("a healthy first choice is used directly")
  func noFailoverWhenHealthy() async {
    let req = request()
    let secondWasTried = Mutex(false)
    let session = FailoverChatSession(candidates: [
      candidate(
        "first", model: "a", events: answered(req.assistantMessageID, model: "a", text: "hi")),
      candidate(
        "second", model: "b", events: answered(req.assistantMessageID, model: "b", text: "x")
      ) { _ in
        secondWasTried.set(true)
      },
    ])

    let events = await drain(session, req)

    #expect(secondWasTried.value == false)
    guard case .messageStart(let start) = events[0] else {
      Issue.record("expected messageStart, got \(events[0])")
      return
    }
    #expect(start.server == nil)
  }

  @Test("no candidates still terminates the log")
  func emptyCandidatesTerminate() async {
    let events = await drain(FailoverChatSession(candidates: []), request())

    #expect(events.count == 2)
    #expect(events.last.map { if case .done = $0 { return true } else { return false } } == true)
    guard case .error(let error)? = events.first else {
      Issue.record("expected the no-server error first")
      return
    }
    #expect(error.code == .unknown)
    #expect(error.messageKey == .noServer)
  }

  @Test("an unreachable hub falls back to the on-device model")
  func unreachableHubFallsToOnDevice() async {
    let req = request()
    let session = FailoverChatSession(candidates: [
      candidate("hub", model: "lmstudio/qwen3", events: unreachable(req.assistantMessageID)),
      candidate(
        "on-device", model: "apple-on-device",
        events: answered(req.assistantMessageID, model: "apple-on-device", text: "offline")),
    ])

    let events = await drain(session, req)

    guard case .messageStart(let start) = events[0] else {
      Issue.record("expected messageStart first, got \(events[0])")
      return
    }
    #expect(start.server == "on-device", "the turn is answered rather than failed")
    #expect(
      !events.contains { if case .error = $0 { return true } else { return false } },
      "an unreachable hub contributes nothing to the log, like any skipped server"
    )
  }

}

private final class Mutex<Value: Sendable>: @unchecked Sendable {
  private let lock = NSLock()
  private var storage: Value

  init(_ value: Value) { storage = value }

  var value: Value {
    lock.lock()
    defer { lock.unlock() }
    return storage
  }

  func set(_ newValue: Value) {
    lock.lock()
    defer { lock.unlock() }
    storage = newValue
  }
}

extension Mutex where Value: RangeReplaceableCollection, Value.Element: Sendable {
  func append(_ element: Value.Element) {
    lock.lock()
    defer { lock.unlock() }
    storage.append(element)
  }
}
