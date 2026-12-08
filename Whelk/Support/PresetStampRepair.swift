import Foundation
import WhelkKit

enum PresetStampRepair {

  struct Outcome: Equatable {
    var repaired = 0

    var unrepaired = 0

    var unread = false
  }

  @discardableResult
  static func run(
    presets read: () throws -> [PresetRecord],
    save: (PresetRecord) throws -> Void,
    repairedStamp: (PresetRecord) -> Date?
  ) -> Outcome {
    var outcome = Outcome()

    let presets: [PresetRecord]
    do {
      presets = try read()
    } catch {
      outcome.unread = true
      return outcome
    }

    for preset in presets {
      guard let corrected = repairedStamp(preset) else { continue }

      var candidate = preset
      candidate.exportedAt = corrected
      do {
        try save(candidate)
        outcome.repaired += 1
      } catch {
        outcome.unrepaired += 1
      }
    }

    return outcome
  }
}
