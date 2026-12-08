import Foundation
import Synchronization

public final class LiveTranscript: Sendable {
  private let conversationID: ConversationID
  private let record: WhelkRecord
  private let projector: Projector
  private let resumable: Mutex<ResumableTranscript>

  init(conversationID: ConversationID, record: WhelkRecord, projector: Projector) {
    self.conversationID = conversationID
    self.record = record
    self.projector = projector
    resumable = Mutex(ResumableTranscript(makeFold: { projector.makeResumableFold() }))
  }

  public func updates() -> AsyncThrowingStream<TranscriptState, any Error> {
    let conversationID = conversationID
    return record.observe(
      when: { $0.touches("event", conversation: conversationID) },
      read: { [self] in try state() })
  }

  public func now() async throws -> TranscriptState {
    try await Task.detached(priority: .userInitiated) { [self] in try state() }.value
  }

  private func state() throws -> TranscriptState {
    let conversation = conversationID.rawValue
    let store = record.store
    let projector = projector
    return try resumable.withLock { resumable in
      try resumable.state(
        total: Int(try store.eventCount(conversationId: conversation)),
        after: { cursor in
          try store.events(conversationId: conversation, after: cursor).map(FoldRow.init)
        },
        ifNotResumable: {
          try projector.reduce(
            try store.events(conversationId: conversation, after: nil).map(EventRecord.init))
        })
    }
  }
}
