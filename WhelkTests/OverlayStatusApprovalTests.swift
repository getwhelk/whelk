import Testing

@testable import Whelk

struct OverlayStatusApprovalTests {
  @Test func needsApprovalCarriesItsOwnSentence() {
    let status = OverlayStatus.needsApproval("allow it in settings")
    #expect(status.sentence == "allow it in settings")
  }

  @Test func needsApprovalIsItsOwnState() {
    #expect(OverlayStatus.needsApproval("x") != OverlayStatus.off)
    #expect(OverlayStatus.needsApproval("x") != OverlayStatus.refused("x"))
  }

  @Test @MainActor func theApprovalSentenceTellsThePersonWhereToAct() {
    let sentence = OverlayManager.needsSystemExtensionApproval
    #expect(!sentence.isEmpty)
    #expect(sentence != OverlayManager.noIdentity)
    #expect(sentence.contains("System Settings"))
  }
}
