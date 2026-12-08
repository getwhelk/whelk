import Foundation

public enum TransportStatus: Sendable, Equatable {
  case waitingForConnectivity
  case streaming
  case reconnecting(attempt: Int)
}

final class ConnectivityWaitDelegate: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
  private let lock = NSLock()
  private var waitTask: Task<Void, Never>?
  private var notified = false
  private var gaveUp = false

  let bound: Duration
  let onWaiting: (@Sendable () -> Void)?

  init(bound: Duration, onWaiting: (@Sendable () -> Void)? = nil) {
    self.bound = bound
    self.onWaiting = onWaiting
  }

  var didGiveUp: Bool {
    lock.withLock { gaveUp }
  }

  func urlSession(_ session: URLSession, taskIsWaitingForConnectivity task: URLSessionTask) {
    let shouldNotify: Bool = lock.withLock {
      let first = !notified
      notified = true
      if waitTask == nil {
        waitTask = Task { [bound, weak self, weak task] in
          try? await Task.sleep(for: bound)
          guard !Task.isCancelled, let self, let task else { return }
          let stillWaiting = self.lock.withLock {
            guard self.waitTask != nil else { return false }
            self.gaveUp = true
            return true
          }
          if stillWaiting {
            task.cancel()
          }
        }
      }
      return first
    }
    if shouldNotify {
      onWaiting?()
    }
  }

  func cancelCountdown() {
    lock.withLock {
      waitTask?.cancel()
      waitTask = nil
    }
  }
}
