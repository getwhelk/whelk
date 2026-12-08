import Foundation
import Testing

@testable import WhelkKit

@Suite("A usage limit survives as an event, not a thrown error")
struct RateLimitEventTests {
  @Test("retry_after round-trips on the wire")
  func retryAfterPersists() throws {
    let event = SessionEvent.error(
      SessionError(
        code: .rateLimited, message: "refused", retryAfter: 1_785_000_000
      ))
    let data = try JSONEncoder().encode(event)
    let object = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(object["code"] as? String == "rate_limited")
    #expect(object["retry_after"] as? Int == 1_785_000_000)
    #expect(try JSONDecoder().decode(SessionEvent.self, from: data) == event)
  }
}
