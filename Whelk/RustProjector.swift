import Foundation
import WhelkKit

struct RustProjector: Projector {
  func makeResumableFold() -> (any ResumableFold)? { RustResumableFold() }

  func reduce(_ records: [EventRecord]) throws -> TranscriptState {
    let json = foldEventLog(events: try Self.timedForCore(records))
    guard !json.isEmpty else {
      throw LogDecodeError(detail: "whelk-core refused the event log")
    }
    guard let data = json.data(using: .utf8),
      let state = try? JSONDecoder().decode(TranscriptState.self, from: data)
    else {
      throw LogDecodeError(detail: "TranscriptState failed to decode")
    }
    return state
  }

  static func logged(_ records: [EventRecord]) throws -> [LoggedEvent] {
    let encoder = JSONEncoder()
    return try records.map { record in
      guard let data = try? encoder.encode(record.event) else {
        throw LogDecodeError(detail: "an event failed to encode for whelk-core")
      }
      return LoggedEvent(
        conversationId: record.conversationID.rawValue,
        timestampMs: Int64((record.timestamp.timeIntervalSince1970 * 1000).rounded()),
        eventJson: String(decoding: data, as: UTF8.self)
      )
    }
  }

  static func timedForCore(_ records: [EventRecord]) throws -> [TimedEvent] {
    let encoder = JSONEncoder()
    var rows: [TimedEvent] = []
    rows.reserveCapacity(records.count)
    for record in records {
      guard let data = try? encoder.encode(record.event) else {
        throw LogDecodeError(detail: "an event failed to encode for whelk-core")
      }
      rows.append(
        TimedEvent(
          timestampMs: Int64((record.timestamp.timeIntervalSince1970 * 1000).rounded()),
          eventJson: String(decoding: data, as: UTF8.self)
        ))
    }
    return rows
  }

  static func encodeForCore(_ events: [SessionEvent]) throws -> [String] {
    let encoder = JSONEncoder()
    var lines: [String] = []
    lines.reserveCapacity(events.count)
    for event in events {
      guard let data = try? encoder.encode(event) else {
        throw LogDecodeError(detail: "an event failed to encode for whelk-core")
      }
      lines.append(String(decoding: data, as: UTF8.self))
    }
    return lines
  }
}

private final class RustResumableFold: ResumableFold {
  private let folder = TranscriptFolder()
  private var held = TranscriptState()

  func apply(_ rows: [FoldRow]) throws -> TranscriptState {
    let events = rows.map { TimedEvent(timestampMs: $0.timestampMillis, eventJson: $0.payload) }
    guard let patch = folder.apply(events: events) else {
      throw LogDecodeError(detail: "whelk-core refused a batch of events")
    }
    guard let data = patch.stateJson.data(using: .utf8),
      var next = try? JSONDecoder().decode(TranscriptState.self, from: data)
    else {
      throw LogDecodeError(detail: "TranscriptState failed to decode")
    }
    var kept = Array(held.messages.prefix(Int(patch.keepMessages)))
    if let appendJson = patch.appendJson {
      guard let data = appendJson.data(using: .utf8),
        let append = try? JSONDecoder().decode(SegmentAppend.self, from: data),
        kept.indices.contains(append.message)
      else {
        throw LogDecodeError(detail: "SegmentAppend failed to decode")
      }
      append.apply(to: &kept[append.message])
    }
    next.messages = kept + next.messages
    held = next
    return held
  }
}
