import Foundation
import WhelkKit

enum RecordSealCheck {
  static func label(_ state: SealState, _ signature: SignatureState) -> String? {
    switch state {
    case .intact:
      break
    case .unsealed:
      return nil
    case .broken(let atSeq, let reason):
      return brokenLabel(reason: reason, atSeq: atSeq)
    }
    switch signature {
    case .signed, .unsigned:
      return nil
    case .forged:
      return String(
        localized:
          "Seal broken: this conversation was signed by a device, and the signature no longer matches.",
        comment: "Shown when a sealed conversation's signature does not verify."
      )
    }
  }

  static var meaning: String {
    String(
      localized:
        "A seal shows that this device wrote each entry and that nothing changed it since. It does not show that a reply is correct. An edit to the record breaks it, and so can a restore from an old backup or a fault in Whelk.",
      comment: "Under a broken seal: what a seal proves, what it does not, and what breaks it."
    )
  }

  private static func brokenLabel(reason: SealBreak, atSeq: UInt64) -> String {
    switch reason {
    case .rewritten:
      return String(
        localized: "Seal broken: an entry in this conversation was changed after it was written.",
        comment: "Shown when the record's chain does not match its contents."
      )
    case .removed:
      return String(
        localized: "Seal broken: an entry is missing from this conversation.",
        comment: "Shown when a row was deleted from the record."
      )
    case .reordered:
      return String(
        localized: "Seal broken: this conversation's entries are out of order.",
        comment: "Shown when the record's rows are not in sequence order."
      )
    }
  }
}
