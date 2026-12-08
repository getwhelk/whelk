import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Preset provenance notes")
struct PresetProvenanceNoteTests {
  private func sentence(_ status: ProvenanceStatus, _ origin: String?) -> String? {
    PresetProvenanceNote.sentence(for: status, origin: origin)
  }

  @Test("a locally made preset says nothing")
  func locallyMadeIsSilent() {
    #expect(sentence(.unrecorded, nil) == nil)
    #expect(sentence(.unrecorded, PresetArrival.handMade) == nil)
    #expect(sentence(.intact, PresetArrival.handMade) == nil)
  }

  @Test("a preset that arrived with nothing to check says so")
  func arrivedUnrecordedIsReported() {
    #expect(sentence(.unrecorded, PresetArrival.url)?.contains("Nothing records") == true)
    #expect(sentence(.unrecorded, PresetArrival.team)?.contains("Nothing records") == true)
  }

  @Test("an intact preset says where it came from")
  func intactNamesItsOrigin() {
    #expect(sentence(.intact, PresetArrival.team)?.contains("your team") == true)
    #expect(sentence(.intact, PresetArrival.url)?.contains("a file") == true)
  }

  @Test("an origin from a later build is silent rather than misreported")
  func unknownOriginIsSilent() {
    #expect(sentence(.intact, "marketplace") == nil)
  }

  @Test("the two failures are reported whatever the origin")
  func failuresAreNeverSilent() {
    for origin in [nil, PresetArrival.handMade, PresetArrival.url, PresetArrival.team] {
      #expect(sentence(.altered, origin)?.contains("not the original") == true)
      #expect(sentence(.signatureRejected, origin)?.contains("could not be verified") == true)
    }
  }

  @Test("a signed preset carries the name the key attested")
  func signedCarriesItsSigner() {
    #expect(sentence(.signed(by: "Acme"), PresetArrival.team)?.contains("Acme") == true)
  }

  @Test("only the two failures are failures")
  func onlyFailuresAreFailures() {
    #expect(PresetProvenanceNote.isFailure(.altered))
    #expect(PresetProvenanceNote.isFailure(.signatureRejected))
    #expect(!PresetProvenanceNote.isFailure(.unrecorded))
    #expect(!PresetProvenanceNote.isFailure(.intact))
    #expect(!PresetProvenanceNote.isFailure(.signed(by: "Acme")))
  }

  @Test("the rejection sentence does not claim a key comparison")
  func rejectionDoesNotClaimAKey() {
    let text = try? #require(sentence(.signatureRejected, PresetArrival.team))
    #expect(text?.lowercased().contains("key") == false)
  }
}
