import Foundation
import WhelkCore

public struct PiAdapter: AgentSession {
  let transport: any PiTransport

  public var onFileChange: (@Sendable (FileDiff) -> Void)?

  public final class TurnCompletion: @unchecked Sendable {
    private let lock = NSLock()
    private var settled = false

    func markSettled(_ value: Bool) {
      lock.withLock { settled = value }
    }

    public var value: Bool {
      lock.withLock { settled }
    }
  }

  public let turnCompletion = TurnCompletion()

  public var didSettle: Bool { turnCompletion.value }

  public init(transport: any PiTransport) {
    self.transport = transport
  }

  public func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        await run(request, into: continuation)
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  private func run(
    _ request: ChatRequest, into continuation: AsyncStream<SessionEvent>.Continuation
  ) async {
    var mapper = PiStreamMapper(firstMessageID: request.assistantMessageID.rawValue)
    mapper.onFileChange = onFileChange
    var reachedSettled = false

    func yield(_ events: [SessionEvent]) {
      for event in events { continuation.yield(event) }
    }

    do {
      let lines = try await transport.open()
      try await transport.send(
        PiCommand.prompt(message: request.messages.last?.content ?? "").jsonLine)

      for await line in lines {
        yield(mapper.map(line))
        if mapper.sawSettled {
          reachedSettled = true
          break
        }
        try Task.checkCancellation()
      }

      if !reachedSettled {
        if !mapper.sawError {
          yield([
            .error(
              PiTransportError.dropped("pi stdout closed before agent_settled")
                .sessionError(messageID: mapper.errorMessageID))
          ])
        }
        yield(mapper.finish(outcome: .failed))
      }
      await transport.close()
    } catch is CancellationError {
      fireAbort()
      yield(mapper.finish(outcome: .cancelled))
    } catch let transportError as PiTransportError {
      if !mapper.sawError {
        yield([.error(transportError.sessionError(messageID: mapper.errorMessageID))])
      }
      yield(mapper.finish(outcome: .failed))
      await transport.close()
    } catch {
      if !mapper.sawError {
        yield([
          .error(
            SessionError(
              code: .unknown,
              message: SessionError.sentence(for: .agentFailedUnclassified),
              underlying: String(describing: error),
              messageID: mapper.errorMessageID,
              messageKey: .agentFailedUnclassified
            ))
        ])
      }
      yield(mapper.finish(outcome: .failed))
      await transport.close()
    }

    turnCompletion.markSettled(reachedSettled)
  }

  private static let reconcileRequestID = "reconcile"

  public func reconcile(
    since cursor: String?, superseding: [MessageID]
  ) async throws -> (events: [SessionEvent], leafId: String?) {
    let lines = try await transport.open()
    do {
      try await transport.send(
        PiCommand.getEntries(since: cursor, id: Self.reconcileRequestID).jsonLine)
    } catch {
      await transport.close()
      throw error
    }

    for await line in lines {
      guard let answer = piEntries(response: line, superseding: superseding.map(\.rawValue)),
        answer.command == "get_entries", answer.id == Self.reconcileRequestID
      else { continue }
      await transport.close()
      return (SessionEvent.fromCore(answer.events), answer.leafId)
    }

    await transport.close()
    throw PiTransportError.dropped("pi stdout closed before a get_entries response arrived")
  }

  public func respond(to request: PermissionRequestID, selecting option: PermissionOptionID)
    async throws
  {
    let command = PiCommand.permissionResponse(id: request.rawValue, optionID: option.rawValue)
    try await transport.send(command.jsonLine)
  }

  public func steer(_ text: String) async throws {
    try await transport.send(PiCommand.steer(message: text).jsonLine)
  }

  private func fireAbort() {
    let transport = transport
    Task {
      try? await transport.send(PiCommand.abort.jsonLine)
      await transport.close()
    }
  }
}
