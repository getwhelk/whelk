import Testing

@testable import Whelk
@testable import WhelkKit

struct StreamedTypesParityTests {
  @Test func theStreamedTypesThatLeaveTheListAloneMatchTheCore() {
    #expect(SessionEvent.streamedTypeTags == Set(streamedEventTypes()))
  }
}
