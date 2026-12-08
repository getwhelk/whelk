import Foundation
import Testing

@testable import WhelkKit

@Suite("Model exposure")
struct ModelExposureTests {
  private func decode(_ json: String) throws -> [ModelInfo] {
    let list = try JSONDecoder().decode(WireModelList.self, from: Data(json.utf8))
    return (list.data ?? []).map {
      ModelInfo(
        id: $0.id, ownedBy: $0.ownedBy,
        exposure: $0.whelkExposure.flatMap(ModelExposure.init(rawValue:)))
    }
  }

  @Test("a server's exposure decodes")
  func hubExposureDecodes() throws {
    let models = try decode(
      #"{"data":[{"id":"a","whelk_exposure":"local"},{"id":"b","whelk_exposure":"cloud"}]}"#)
    #expect(models[0].exposure == .local)
    #expect(models[1].exposure == .cloud)
    #expect(models[1].resolvedExposure == .cloud)
  }

  @Test("a server that says nothing decodes and reads as local")
  func absenceReadsAsLocal() throws {
    let models = try decode(#"{"data":[{"id":"qwen3","owned_by":"lmstudio"}]}"#)
    #expect(models[0].exposure == nil)
    #expect(models[0].resolvedExposure == .local)
    #expect(models[0].ownedBy == "lmstudio")
  }

  @Test("the wire spellings are local and cloud")
  func wireSpellings() {
    #expect(ModelExposure.local.rawValue == "local")
    #expect(ModelExposure.cloud.rawValue == "cloud")
    #expect(ModelExposure(rawValue: "nonsense") == nil)
  }
}
