import Foundation

public actor SessionRunner {
  public struct TurnOptions: Sendable {
    public var userText: String?
    public var userMessageID: MessageID
    public var userSupersedes: MessageID?
    public var assistantSupersedes: MessageID?
    public var mentionSnapshots: [ContextSnapshot]
    public var images: [String]

    public init(
      userText: String? = nil,
      userMessageID: MessageID = .generate(),
      userSupersedes: MessageID? = nil,
      assistantSupersedes: MessageID? = nil,
      mentionSnapshots: [ContextSnapshot] = [],
      images: [String] = []
    ) {
      self.userText = userText
      self.userMessageID = userMessageID
      self.userSupersedes = userSupersedes
      self.assistantSupersedes = assistantSupersedes
      self.mentionSnapshots = mentionSnapshots
      self.images = images
    }
  }

  public enum RunnerError: Error, Sendable {
    case busy
    case recordWriteFailed(underlying: String)

    public var userMessage: String {
      switch self {
      case .busy:
        String(
          localized:
            "This conversation is already running a turn. Wait for it to finish, or stop it.",
          bundle: .module,
          comment: "Shown when a turn is started while one is already running."
        )
      case .recordWriteFailed:
        SessionError.sentence(for: .recordWriteRefused)
      }
    }
  }

  private let store: ConversationStore
  private let flushInterval: Duration
  private var activeTask: Task<Void, Never>?
  public private(set) var activeConversation: ConversationID?

  private var pendingDelta: MessageDelta?
  private var pendingConversation: ConversationID?
  private var flushTask: Task<Void, Never>?

  private var assistantReachedLog = false

  private var assistantEndedInLog = false

  private var writeFailure: (any Error)?

  public init(store: ConversationStore, flushInterval: Duration = .milliseconds(33)) {
    self.store = store
    self.flushInterval = flushInterval
  }

  public var isRunning: Bool {
    activeTask != nil
  }

  public func run(
    _ request: ChatRequest,
    in conversationID: ConversationID,
    using session: any ChatSession,
    options: TurnOptions = TurnOptions()
  ) async throws {
    guard activeTask == nil else {
      throw RunnerError.busy
    }
    assistantReachedLog = false
    assistantEndedInLog = false

    if let text = options.userText {
      try store.appendBatch(
        [
          .messageStart(
            MessageStart(
              messageID: options.userMessageID, role: .user, supersedes: options.userSupersedes
            )),
          .messageDelta(MessageDelta(messageID: options.userMessageID, text: text)),
          .messageEnd(MessageEnd(messageID: options.userMessageID, stopReason: .natural)),
        ]
          + options.mentionSnapshots.map { snapshot in
            var stamped = snapshot
            stamped.messageID = options.userMessageID
            return SessionEvent.contextSnapshot(stamped)
          }, to: conversationID)
    }

    let task = Task {
      var sawDone = false
      var assistantStarted = false
      var assistantEnded = false

      for await streamed in session.stream(request) {
        var event = streamed
        if case .messageDelta(let delta) = event {
          self.bufferDelta(delta, in: conversationID)
          continue
        }
        if case .messageStart(var start) = event, start.messageID == request.assistantMessageID {
          assistantStarted = true
          if let supersedes = options.assistantSupersedes {
            start.supersedes = supersedes
            event = .messageStart(start)
          }
        }
        if case .messageEnd(let end) = event, end.messageID == request.assistantMessageID {
          assistantEnded = true
        }
        if case .done = event {
          sawDone = true
        }
        self.flushPendingDelta()
        self.record(event, in: conversationID)
        if case .messageStart(let start) = event,
          start.messageID == request.assistantMessageID,
          self.writeFailure == nil
        {
          self.assistantReachedLog = true
        }
        if case .messageEnd(let end) = event,
          end.messageID == request.assistantMessageID,
          self.writeFailure == nil
        {
          self.assistantEndedInLog = true
        }
        if self.writeFailure != nil { break }
      }
      self.flushTask?.cancel()
      self.flushTask = nil
      self.flushPendingDelta()

      if !sawDone {
        var terminal: [SessionEvent] = []
        if assistantStarted, !assistantEnded {
          terminal.append(
            .messageEnd(
              MessageEnd(
                messageID: request.assistantMessageID, stopReason: .cancelled
              )))
        }
        terminal.append(.done(Done()))
        self.recordBatch(terminal, in: conversationID)
      }
    }

    activeTask = task
    activeConversation = conversationID
    defer {
      activeTask = nil
      activeConversation = nil
    }
    await task.value

    if let failure = writeFailure {
      writeFailure = nil
      var terminal: [SessionEvent] = [
        .error(
          SessionError(
            code: .unknown,
            message: SessionError.sentence(for: .recordWriteRefused),
            underlying: String(describing: failure),
            messageID: assistantReachedLog ? request.assistantMessageID : nil,
            messageKey: .recordWriteRefused
          ))
      ]
      if assistantReachedLog, !assistantEndedInLog {
        terminal.append(
          .messageEnd(
            MessageEnd(
              messageID: request.assistantMessageID, stopReason: .error
            )))
      }
      terminal.append(.done(Done()))
      _ = try? store.appendBatch(terminal, to: conversationID)
      throw RunnerError.recordWriteFailed(underlying: String(describing: failure))
    }
  }

  private func record(_ event: SessionEvent, in conversationID: ConversationID) {
    guard writeFailure == nil else { return }
    do {
      _ = try store.append(event, to: conversationID)
    } catch {
      writeFailure = error
    }
  }

  private func recordBatch(_ events: [SessionEvent], in conversationID: ConversationID) {
    guard writeFailure == nil else { return }
    do {
      _ = try store.appendBatch(events, to: conversationID)
    } catch {
      writeFailure = error
    }
  }

  public func stop() {
    activeTask?.cancel()
  }

  private func bufferDelta(_ delta: MessageDelta, in conversationID: ConversationID) {
    if var pending = pendingDelta,
      pending.messageID == delta.messageID,
      pending.channel == delta.channel,
      pendingConversation == conversationID
    {
      pending.text += delta.text
      pendingDelta = pending
    } else {
      flushPendingDelta()
      pendingDelta = delta
      pendingConversation = conversationID
    }
    if flushTask == nil {
      flushTask = Task { [flushInterval] in
        try? await Task.sleep(for: flushInterval)
        guard !Task.isCancelled else { return }
        self.flushTask = nil
        self.flushPendingDelta()
      }
    }
  }

  private func flushPendingDelta() {
    guard let delta = pendingDelta, let conversationID = pendingConversation else { return }
    pendingDelta = nil
    pendingConversation = nil
    record(.messageDelta(delta), in: conversationID)
  }
}
