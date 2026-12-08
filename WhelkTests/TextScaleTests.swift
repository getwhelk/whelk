import Testing

@testable import Whelk

@MainActor
struct TextScaleTests {
  private func atActualSize(_ body: (TextScale) -> Void) {
    let scale = TextScale.shared
    let stored = scale.factor
    defer { scale.factor = stored }
    scale.reset()
    body(scale)
  }

  @Test("Make Text Bigger stops at 200 percent")
  func biggerStopsAtTwice() {
    atActualSize { scale in
      for _ in 0..<10 { scale.enlarge() }
      #expect(scale.factor == 2)
      #expect(!scale.canEnlarge)
      #expect(WhelkFont.scale == 2)
    }
  }

  @Test("Make Text Smaller stops at 100 percent, and Normal Size goes back to it")
  func smallerAndNormalSize() {
    atActualSize { scale in
      scale.enlarge()
      scale.enlarge()
      scale.reduce()
      #expect(scale.factor == 1.25)
      scale.enlarge()
      scale.reset()
      #expect(scale.isActualSize)
      scale.reduce()
      #expect(scale.factor == 1)
      #expect(!scale.canReduce)
    }
  }
}
