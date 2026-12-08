import Foundation
import WhelkKit

func stampForExport(_ preset: WhelkKit.SharedPreset) -> WhelkKit.SharedPreset {
  guard preset.fingerprint == nil,
    preset.origin == nil || preset.origin == PresetArrival.handMade
  else { return preset }

  let stamped = stampPreset(preset: preset.toCore(), origin: .handMade)

  var out = preset
  out.origin = stamped.origin
  out.fingerprint = stamped.fingerprint
  out.signedBy = stamped.signedBy
  out.signature = stamped.signature
  return out
}

func provenance(of preset: PresetRecord) -> ProvenanceStatus {
  checkPresetProvenance(
    preset: preset.shared.toCore(),
    publicKey: Data(),
    verifier: PresetSignatureVerifier()
  )
}

func repairedStamp(of preset: PresetRecord) -> Date? {
  guard preset.exportedAt != nil else { return nil }
  return repairPresetStamp(preset: preset.shared.toCore())
    .map { Date(timeIntervalSince1970: TimeInterval($0.exportedAt)) }
}

func repairingStamp(_ preset: WhelkKit.SharedPreset) -> WhelkKit.SharedPreset {
  guard let repaired = repairPresetStamp(preset: preset.toCore()) else { return preset }
  var out = preset
  out.exportedAt = Date(timeIntervalSince1970: TimeInterval(repaired.exportedAt))
  return out
}

extension PresetRecord {
  fileprivate var shared: WhelkKit.SharedPreset {
    WhelkKit.SharedPreset(
      name: name,
      systemPrompt: systemPrompt,
      modelID: modelID,
      connectorIDs: connectorIDs,
      author: author,
      exportedAt: exportedAt ?? Date(),
      origin: origin,
      fingerprint: fingerprint,
      signedBy: signedBy,
      signature: signature
    )
  }
}

extension WhelkKit.SharedPreset {
  fileprivate func toCore() -> WhelkCore.SharedPreset {
    WhelkCore.SharedPreset(
      version: UInt32(version),
      name: name,
      systemPrompt: systemPrompt,
      modelId: modelID,
      connectorIds: connectorIDs,
      author: author,
      exportedAt: Int64(exportedAt.timeIntervalSince1970),
      origin: origin,
      fingerprint: fingerprint,
      signedBy: signedBy,
      signature: signature
    )
  }
}

enum PresetProvenanceNote {
  static func sentence(for status: ProvenanceStatus, origin: String?) -> String? {
    switch status {
    case .unrecorded:
      guard let origin, origin != PresetArrival.handMade else { return nil }
      return String(
        localized: "Nothing records where this came from.",
        comment: "Shown on a preset that arrived from elsewhere carrying no fingerprint."
      )
    case .altered:
      return String(
        localized: "Edited since it was written. This is not the original.",
        comment: "Shown on a preset whose body no longer matches its recorded fingerprint."
      )
    case .intact:
      switch origin {
      case PresetArrival.team:
        return String(
          localized: "From your team. Unchanged since it was written.",
          comment: "Shown on a preset that arrived with a team's roster and still matches."
        )
      case PresetArrival.url:
        return String(
          localized: "From a file. Unchanged since it was written.",
          comment: "Shown on a preset imported from a file and still matching its fingerprint."
        )
      default:
        return nil
      }
    case .signed(let by):
      return String(
        localized: "Signed by \(by).",
        comment: "Shown on a preset whose signature verified. The name is the signer's."
      )
    case .signatureRejected:
      return String(
        localized: "This signature could not be verified. Treat it as unverified.",
        comment: "Shown on a preset whose signature is malformed or did not verify."
      )
    }
  }

  static func isFailure(_ status: ProvenanceStatus) -> Bool {
    switch status {
    case .altered, .signatureRejected: true
    case .unrecorded, .intact, .signed: false
    }
  }
}
