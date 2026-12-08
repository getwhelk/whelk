import Foundation

extension TranscriptMessage {
  public struct Progress: Sendable, Equatable {
    public var elapsedMs: Int64
    public var timeToFirstTokenMs: Int64?
    public var outputTokens: UInt32?
    public var tokensPerSecond: Double?
    public var finished: Bool
  }

  public func progress(nowMs: Int64) -> Progress? {
    guard role == .assistant, let started = startedAtMs else { return nil }
    let finished = !isStreaming
    let end = endedAtMs ?? nowMs
    let elapsed = max(0, end - started)
    let timeToFirstToken = firstDeltaAtMs.map { max(0, $0 - started) }
    let finalTokens = usage?.completionTokens.flatMap { $0 > 0 ? UInt32($0) : nil }
    let output = finished ? (finalTokens ?? outputTokens) : outputTokens
    var perSecond: Double?
    if let first = firstDeltaAtMs, let tokens = output, tokens > 0 {
      let seconds = Double(max(0, end - first)) / 1000.0
      if seconds > 0 { perSecond = Double(tokens) / seconds }
    }
    return Progress(
      elapsedMs: elapsed,
      timeToFirstTokenMs: timeToFirstToken,
      outputTokens: output,
      tokensPerSecond: perSecond,
      finished: finished
    )
  }

  public func progressLabel(nowMs: Int64) -> String? {
    guard let progress = progress(nowMs: nowMs) else { return nil }
    if progress.finished, error != nil || stopReason == .error || stopReason == .cancelled {
      return String(
        localized: "Stopped",
        bundle: .module,
        comment: "Shown when a Work turn stopped without finishing."
      )
    }
    func rate(_ tokens: UInt32) -> String {
      if let perSecond = progress.tokensPerSecond, perSecond > 0 {
        return "\(tokens) tok · \(Int(perSecond.rounded())) tok/s"
      }
      return "\(tokens) tok"
    }
    let seconds = String(format: "%.1fs", Double(progress.elapsedMs) / 1000.0)
    if progress.timeToFirstTokenMs == nil && !progress.finished { return seconds }
    if let tokens = progress.outputTokens { return rate(tokens) }
    if !progress.finished { return seconds }
    return nil
  }
}
