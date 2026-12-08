import Foundation
import Testing

@testable import WhelkKit

@Suite("Adapter request construction")
struct AdapterRequestTests {

  @Test("Open WebUI is a recognized dialect with an /api prefix")
  func openWebUIDialect() throws {
    #expect(Dialect.openWebUI.displayName == "Open WebUI")
    #expect(Dialect.openWebUI.defaultPort == 3000)
    #expect(Dialect.openWebUI.apiPathPrefix == "api")
    #expect(Dialect.allCases.contains(.openWebUI))
  }

  @Test("preset ports for onboarding quick-add")
  func presetPorts() {
    for dialect in Dialect.allCases {
      let expected: Int? =
        switch dialect {
        case .lmStudio: 1234
        case .ollama: 11434
        case .mlxLM: 8081
        case .llamaCpp: 8080
        case .vllm: 8000
        case .openWebUI: 3000
        case .unsloth: nil
        case .generic: nil
        }
      #expect(dialect.defaultPort == expected, "\(dialect)")
    }
  }
}
