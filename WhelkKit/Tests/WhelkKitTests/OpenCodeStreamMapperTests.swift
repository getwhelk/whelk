import Foundation
import Testing

@testable import WhelkKit

private func mapOpenCodeFixture(
  _ name: String,
  sessionID: String,
  outcome: OpenCodeStreamMapper.Outcome? = nil
) throws -> [SessionEvent] {
  let url = try #require(
    Bundle.module.url(forResource: name, withExtension: "sse", subdirectory: "Fixtures/OpenCode"),
    "missing fixture \(name).sse"
  )
  let data = try Data(contentsOf: url)
  let frames = SseFrameDecoder()
  var mapper = OpenCodeStreamMapper(sessionID: sessionID)
  var events: [SessionEvent] = []
  for frame in frames.push(bytes: data) + frames.finish() {
    events += mapper.map(frame)
  }
  if let outcome {
    events += mapper.finish(outcome: outcome)
  }
  return events
}

extension SseFrame {
  fileprivate init(data: String) { self.init(data: data, id: nil) }
}

@Suite("OpenCode stream mapper")
struct OpenCodeStreamMapperTests {

  private let textSession = "ses_07d01700cffePsb9c4WVyZVS3P"
  private let toolSession = "ses_07d026dd7ffeOu3mmff2WGXkpx"
  private let permissionSession = "ses_07d00aef6ffe1CIwerReb0bUS7"

  @Test("text turn: start, streamed deltas, natural end with usage, done")
  func textTurn() throws {
    let events = try mapOpenCodeFixture("opencode_text_turn", sessionID: textSession)

    guard case .messageStart(let start) = events.first else {
      Issue.record("expected messageStart first, got \(String(describing: events.first))")
      return
    }
    #expect(start.role == .assistant)
    #expect(start.model == "qwen3-coder-next-mlx")

    let text = events.compactMap { event -> String? in
      if case .messageDelta(let delta) = event, delta.channel == .text { return delta.text }
      return nil
    }.joined()
    #expect(!text.isEmpty)
    #expect(!events.contains { if case .toolCallStart = $0 { true } else { false } })

    guard case .messageEnd(let end) = events.dropLast().last else {
      Issue.record("expected messageEnd before done, got \(events.suffix(2))")
      return
    }
    #expect(end.stopReason == .natural)
    #expect((end.usage?.totalTokens ?? 0) > 0)
    #expect(events.last == .done(Done()))
  }

  @Test("tool turn: start/args/end with result, toolUse stop reason")
  func toolTurn() throws {
    let events = try mapOpenCodeFixture("opencode_tool_turn", sessionID: toolSession)

    guard
      case .toolCallStart(let start)? = events.first(where: {
        if case .toolCallStart = $0 { true } else { false }
      })
    else {
      Issue.record("expected a toolCallStart")
      return
    }
    #expect(start.name == "bash")

    let updates = events.compactMap { event -> String? in
      if case .toolCallUpdate(let update) = event, update.toolCallID == start.toolCallID {
        return update.argumentsFragment
      }
      return nil
    }
    #expect(updates.joined().contains("command"))

    guard
      case .toolCallEnd(let end)? = events.first(where: {
        if case .toolCallEnd(let end) = $0, end.toolCallID == start.toolCallID {
          true
        } else {
          false
        }
      })
    else {
      Issue.record("expected a toolCallEnd for \(start.toolCallID)")
      return
    }
    #expect(end.status == .completed)
    #expect(end.result?.isEmpty == false)

    guard case .messageEnd(let messageEnd) = events.dropLast().last else {
      Issue.record("expected messageEnd before done")
      return
    }
    #expect(messageEnd.stopReason == .natural)
    #expect(
      events.contains {
        if case .messageEnd(let end) = $0 { end.stopReason == .toolUse } else { false }
      })
    #expect(events.last == .done(Done()))

    let state = ConversationProjection.reduce(events)
    #expect(!state.messages.isEmpty)
    for message in state.messages {
      #expect(!message.isStreaming, "message \(message.id) left streaming")
    }
    #expect(!state.isStreaming)
  }

  @Test("session.error before idle fails the turn — never a natural completion")
  func errorOutcome() {
    var mapper = OpenCodeStreamMapper(sessionID: "ses_e")
    _ = mapper.map(
      SseFrame(
        data:
          #"{"type":"message.updated","properties":{"sessionID":"ses_e","info":{"id":"msg_1","role":"assistant"}}}"#
      ))
    _ = mapper.map(
      SseFrame(
        data:
          #"{"type":"session.error","properties":{"sessionID":"ses_e","error":{"name":"APIError","data":{"message":"boom","statusCode":500}}}}"#
      ))
    let terminal = mapper.map(
      SseFrame(
        data: #"{"type":"session.idle","properties":{"sessionID":"ses_e"}}"#
      ))

    guard
      case .messageEnd(let end)? = terminal.first(where: {
        if case .messageEnd = $0 { true } else { false }
      })
    else {
      Issue.record("expected a messageEnd, got \(terminal)")
      return
    }
    #expect(end.stopReason == .error)
  }

  @Test("permission arc: ask emitted mid-turn, grant resumes, tool completes")
  func permissionArc() throws {
    let events = try mapOpenCodeFixture("opencode_permission_ask", sessionID: permissionSession)

    guard
      case .permissionRequest(let request)? = events.first(where: {
        if case .permissionRequest = $0 { true } else { false }
      })
    else {
      Issue.record("expected a permissionRequest")
      return
    }
    #expect(request.title == "Allow bash?")
    #expect(request.detail?.contains("uname -a") == true)
    #expect(request.toolCallID != nil)
    #expect(request.options.map(\.kind) == [.allow, .allowAlways, .deny])

    #expect(request.kind == "bash")
    #expect(request.patterns == ["uname -a"])
    #expect(request.alwaysScope == ["uname *"])
    #expect(request.workingDirectory?.hasSuffix("/project") == true)
    #expect(request.agent == "build")

    #expect(
      events.contains {
        if case .toolCallEnd(let end) = $0 { end.status == .completed } else { false }
      })
    #expect(events.filter { $0 == .done(Done()) }.count == 1)
    #expect(events.last == .done(Done()))
  }

  @Test("resume tail alone also closes cleanly: completed tool with real output")
  func permissionResume() throws {
    let events = try mapOpenCodeFixture("opencode_permission_resume", sessionID: permissionSession)

    #expect(
      events.contains {
        if case .toolCallEnd(let end) = $0 {
          end.status == .completed && end.result?.contains("Darwin") == true
        } else {
          false
        }
      })
    #expect(events.last == .done(Done()))
  }

  @Test("a turn cut off mid-tool synthesizes cancelled terminals via finish()")
  func abandonedTurn() {
    var mapper = OpenCodeStreamMapper(sessionID: "ses_x")
    _ = mapper.map(
      SseFrame(
        data:
          #"{"type":"message.updated","properties":{"sessionID":"ses_x","info":{"id":"msg_1","role":"assistant"}}}"#
      ))
    _ = mapper.map(
      SseFrame(
        data:
          #"{"type":"message.part.updated","properties":{"sessionID":"ses_x","part":{"id":"prt_1","messageID":"msg_1","type":"tool","tool":"bash","callID":"c1","state":{"status":"running","input":{"command":"sleep 99"}}}}}"#
      ))

    let terminal = mapper.finish(outcome: .cancelled)

    #expect(
      terminal.contains {
        if case .toolCallEnd(let end) = $0 { end.status == .cancelled } else { false }
      })
    #expect(
      terminal.dropLast().contains {
        if case .messageEnd(let end) = $0 { end.stopReason == .cancelled } else { false }
      })
    #expect(terminal.last == .done(Done()))
  }

  @Test("session.error maps to an error event with diagnostic underlying")
  func serverError() throws {
    let errorSession = "ses_07d041311ffe6mcwlozTKYF13u"
    let events = try mapOpenCodeFixture("opencode_error_unknown_model", sessionID: errorSession)

    guard
      case .error(let failure)? = events.first(where: {
        if case .error = $0 { true } else { false }
      })
    else {
      Issue.record("expected an error event")
      return
    }
    #expect(failure.message.contains("Model not found"))
    #expect(failure.underlying?.contains("UnknownError") == true)
  }

  @Test("another session's events are invisible")
  func sessionFiltering() throws {
    let events = try mapOpenCodeFixture("opencode_tool_turn", sessionID: "ses_someone_else")
    #expect(events.isEmpty)
  }
}
