import Foundation
import WhelkKit

#if canImport(FoundationModels)
  import FoundationModels
#endif

enum TaskClassifier {
  static func classify(_ draft: String) async -> RouterTask {
    let heuristic = classifyTask(text: draft)
    guard heuristic.confidence == .low else { return heuristic.task }
    if let refined = await onDeviceClassification(draft) { return refined }
    return heuristic.task
  }

  #if canImport(FoundationModels)
    @Generable
    enum RoutedTask: String, Codable {
      case general, code, research
    }

    private static func onDeviceClassification(_ draft: String) async -> RouterTask? {
      guard #available(iOS 26.0, macOS 26.0, *) else { return nil }
      guard case .available = SystemLanguageModel.default.availability else { return nil }
      do {
        let session = LanguageModelSession(
          // lint-copy: not-user-facing — a model-facing prompt, never shown.
          instructions: """
            Classify the user's message into exactly one task type:
            - code: writing, debugging, or explaining code
            - research: looking things up, comparing, or citing sources
            - general: anything else
            """
        )
        let response = try await session.respond(to: draft, generating: RoutedTask.self)
        return routerTaskFromKey(key: response.content.rawValue)
      } catch {
        return nil
      }
    }
  #else
    private static func onDeviceClassification(_ draft: String) async -> RouterTask? { nil }
  #endif
}
