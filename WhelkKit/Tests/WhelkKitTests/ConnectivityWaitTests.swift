import Foundation
import Testing

@testable import WhelkKit

@Suite("Bounded connectivity wait")
struct ConnectivityWaitTests {

  private func unresumedTask() -> (URLSession, URLSessionTask) {
    let session = URLSession(configuration: .ephemeral)
    let task = session.dataTask(with: URLRequest(url: URL(string: "http://192.0.2.1:1/never")!))
    return (session, task)
  }

  @Test("the streaming session waits for connectivity")
  func sessionWaitsForConnectivity() {
    let session = OpenAICompatAdapter.makeStreamingSession()
    #expect(session.configuration.waitsForConnectivity)
  }

  @Test("waiting past the bound cancels the task and records the give-up")
  func boundedWaitGivesUp() async throws {
    let (session, task) = unresumedTask()
    let delegate = ConnectivityWaitDelegate(bound: .milliseconds(50))

    delegate.urlSession(session, taskIsWaitingForConnectivity: task)
    for _ in 0..<300 where !delegate.didGiveUp {
      try await Task.sleep(for: .milliseconds(10))
    }

    #expect(delegate.didGiveUp)
    #expect(task.state != .suspended)
  }

  @Test("connectivity restored before the bound: countdown stops, no give-up")
  func countdownCancelledOnProgress() async throws {
    let (session, task) = unresumedTask()
    let delegate = ConnectivityWaitDelegate(bound: .milliseconds(100))

    delegate.urlSession(session, taskIsWaitingForConnectivity: task)
    delegate.cancelCountdown()
    try await Task.sleep(for: .milliseconds(300))

    #expect(!delegate.didGiveUp)
    #expect(task.state == .suspended)
  }

  @Test("the wait is surfaced exactly once, not per connectivity flap")
  func onWaitingFiresOnce() async throws {
    let (session, task) = unresumedTask()
    let counter = Counter()
    let delegate = ConnectivityWaitDelegate(bound: .seconds(5), onWaiting: { counter.increment() })

    delegate.urlSession(session, taskIsWaitingForConnectivity: task)
    delegate.urlSession(session, taskIsWaitingForConnectivity: task)

    #expect(counter.value == 1)
    delegate.cancelCountdown()
  }

  @Test("giving up maps to actionable VPN copy, coded as a network failure")
  func giveUpErrorCopy() {
    #expect(SessionError.sentence(for: .noNetworkPath, arguments: [:])?.contains("VPN") == true)
  }
}

private final class Counter: @unchecked Sendable {
  private let lock = NSLock()
  private var count = 0
  func increment() { lock.withLock { count += 1 } }
  var value: Int { lock.withLock { count } }
}
