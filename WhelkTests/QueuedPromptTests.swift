import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Queued prompts")
@MainActor
struct QueuedPromptTests {

  private struct Refused: Error {}

  @Test("a send that refuses is recorded as failed")
  func aRefusedSendIsRecordedAsFailed() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Queued")

    environment.queue(
      "the second prompt",
      in: conversation.id,
      reason: .rateLimit,
      notBefore: nil,
      send: { throw Refused() }
    )

    let queued = try environment.conversations.events(for: conversation.id)
      .compactMap { record -> PromptQueued? in
        if case .promptQueued(let event) = record.event { return event }
        return nil
      }
    let id = try #require(queued.first?.queueID, "the prompt should have been queued")

    await environment.fireQueued(id, in: conversation.id)

    let outcomes = try environment.conversations.events(for: conversation.id)
      .compactMap { record -> QueueOutcome? in
        if case .promptDequeued(let event) = record.event { return event.outcome }
        return nil
      }
    #expect(
      outcomes.contains(.failed),
      "a send that never started has to be recorded as failed, not only as sent")
  }

  @Test("a write failure after the turn ran is not recorded as failed")
  func aWriteFailureAfterTheTurnRanKeepsSent() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let conversation = try environment.conversations.createConversation(title: "Queued")

    environment.queue(
      "the prompt that did leave",
      in: conversation.id,
      reason: .rateLimit,
      notBefore: nil,
      send: { throw SessionRunner.RunnerError.recordWriteFailed(underlying: "disk full") }
    )

    let queued = try environment.conversations.events(for: conversation.id)
      .compactMap { record -> PromptQueued? in
        if case .promptQueued(let event) = record.event { return event }
        return nil
      }
    let id = try #require(queued.first?.queueID)

    await environment.fireQueued(id, in: conversation.id)

    let outcomes = try environment.conversations.events(for: conversation.id)
      .compactMap { record -> QueueOutcome? in
        if case .promptDequeued(let event) = record.event { return event.outcome }
        return nil
      }
    #expect(outcomes == [.sent], "the prompt left, so the log must not also say it failed")
  }
}
