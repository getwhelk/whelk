import Foundation

public struct FailoverChatSession: ChatSession {

  public struct Candidate: Sendable {
    public var serverID: ServerID
    public var serverName: String
    public var model: String
    public var session: any ChatSession

    public init(serverID: ServerID, serverName: String, model: String, session: any ChatSession) {
      self.serverID = serverID
      self.serverName = serverName
      self.model = model
      self.session = session
    }
  }

  public var candidates: [Candidate]

  public var onUnreachable: (@Sendable (ServerID) -> Void)?

  public var onCommitted: (@Sendable (Candidate, _ afterSkipping: Int) -> Void)?

  public init(
    candidates: [Candidate],
    onUnreachable: (@Sendable (ServerID) -> Void)? = nil,
    onCommitted: (@Sendable (Candidate, _ afterSkipping: Int) -> Void)? = nil
  ) {
    self.candidates = candidates
    self.onUnreachable = onUnreachable
    self.onCommitted = onCommitted
  }

  public func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream<SessionEvent> { continuation in
      let task = Task {
        await run(request, emit: { continuation.yield($0) })
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  private func run(
    _ request: ChatRequest,
    emit: @Sendable (SessionEvent) -> Void
  ) async {
    var skipped = 0

    for (index, candidate) in candidates.enumerated() {
      let isLast = index == candidates.count - 1
      var attempt = request
      attempt.model = candidate.model

      var committed = false
      var terminal: [SessionEvent] = []

      for await event in candidate.session.stream(attempt) {
        if committed {
          emit(event)
          continue
        }
        switch event {
        case .error, .done:
          terminal.append(event)
        default:
          committed = true
          onCommitted?(candidate, skipped)
          emit(skipped > 0 ? stamping(event, with: candidate) : event)
        }
      }

      if committed { return }
      if Task.isCancelled {
        terminal.forEach(emit)
        return
      }

      if !isLast, isUnreachable(terminal) {
        skipped += 1
        onUnreachable?(candidate.serverID)
        continue
      }
      terminal.forEach(emit)
      return
    }

    emit(
      .error(
        SessionError(
          code: .unknown,
          message: SessionError.sentence(for: .noServer),
          messageID: request.assistantMessageID,
          messageKey: .noServer
        )))
    emit(.done(Done()))
  }

  private func stamping(_ event: SessionEvent, with candidate: Candidate) -> SessionEvent {
    guard case .messageStart(var start) = event else { return event }
    start.server = candidate.serverName
    return .messageStart(start)
  }

  private func isUnreachable(_ terminal: [SessionEvent]) -> Bool {
    terminal.contains { event in
      if case .error(let error) = event { return error.code == .network }
      return false
    }
  }
}
