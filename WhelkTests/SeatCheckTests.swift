import Testing
import WhelkCore

@testable import Whelk

struct SeatCheckTests {
  @Test("the grace window is a positive span")
  func graceIsPositive() {
    #expect(seatLeaseGraceSeconds() > 0)
  }

  @Test("a garbage token pair is rejected, never valid")
  func garbageIsInvalid() {
    let status = checkSeat(
      licenseToken: "not-a-license",
      leaseToken: "not-a-lease",
      now: 1_000,
      highestSeen: 1_000
    )
    guard case .invalid = status else {
      Issue.record("a garbage token pair must not read as a valid seat")
      return
    }
  }

  @Test("an empty token pair is rejected, never valid")
  func emptyIsInvalid() {
    let status = checkSeat(licenseToken: "", leaseToken: "", now: 1_000, highestSeen: 1_000)
    if case .valid = status {
      Issue.record("an empty token pair must never grant a seat")
    }
  }
}
