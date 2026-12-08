import Foundation
import Testing

@testable import WhelkKit

@Suite("Agent route prober")
struct AgentRouteProberTests {

  private func url(_ s: String) -> URL { URL(string: s)! }

  @Test("returns the first reachable URL and its index, honoring order")
  func firstReachableInOrder() async {
    let reachable: Set<String> = ["http://b", "http://c"]
    let recorder = ProbeRecorder(reachable: reachable)
    let prober = AgentRouteProber { await recorder.record($0) }

    let result = await prober.firstReachable(of: [
      url("http://a"), url("http://b"), url("http://c"),
    ])
    #expect(result?.url == url("http://b"))
    #expect(result?.index == 1)
    #expect(await recorder.probed == ["http://a", "http://b"])
  }

  @Test("returns index 0 when the first candidate is reachable")
  func firstWins() async {
    let prober = AgentRouteProber { _ in true }
    let result = await prober.firstReachable(of: [url("http://a"), url("http://b")])
    #expect(result?.index == 0)
    #expect(result?.url == url("http://a"))
  }

  @Test("returns nil when no candidate is reachable")
  func noneReachable() async {
    let prober = AgentRouteProber { _ in false }
    let result = await prober.firstReachable(of: [url("http://a"), url("http://b")])
    #expect(result == nil)
  }

  private actor ProbeRecorder {
    let reachable: Set<String>
    private(set) var probed: [String] = []
    init(reachable: Set<String>) { self.reachable = reachable }

    func record(_ url: URL) -> Bool {
      probed.append(url.absoluteString)
      return reachable.contains(url.absoluteString)
    }
  }
}
