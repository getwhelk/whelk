import Foundation

final class ResumableTranscript: @unchecked Sendable {
  private let makeFold: () -> (any ResumableFold)?
  private var fold: (any ResumableFold)?
  private(set) var cursor: EventCursor?
  private var folded = 0
  private var latest: TranscriptState?

  init(makeFold: @escaping () -> (any ResumableFold)?) {
    self.makeFold = makeFold
    fold = makeFold()
  }

  func state(
    total: Int,
    after: (EventCursor?) throws -> [FoldRow],
    ifNotResumable fallback: () throws -> TranscriptState
  ) throws -> TranscriptState {
    guard fold != nil else { return try fallback() }
    var records = try after(cursor)
    if records.isEmpty, total < folded, let latest {
      return latest
    }
    if folded + records.count != total {
      restart()
      records = try after(nil)
    }
    guard let fold else { return try fallback() }
    do {
      let state = try fold.apply(records)
      folded += records.count
      cursor = records.last?.cursor ?? cursor
      latest = state
      return state
    } catch {
      return try fallback()
    }
  }

  private func restart() {
    fold = makeFold()
    cursor = nil
    folded = 0
    latest = nil
  }
}
