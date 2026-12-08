import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Chat server selection", .serialized)
@MainActor
struct ChatServerSelectionTests {
  @Test("a credentialed but unreachable server still opens a new chat, not pairing")
  func anUnreachableCredentialedServerStaysComposable() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()

    let offline = ServerConfig(
      name: "Offline", baseURL: URL(string: "http://127.0.0.1:9")!, kind: .openAICompat)
    try environment.servers.save(offline)

    #expect(
      environment.credentialedChatServers().contains { $0.id == offline.id },
      "an openAI-compatible server holds a credential before any probe")

    await environment.refreshChatReadiness()

    #expect(
      !environment.usableChatServers().contains { $0.id == offline.id },
      "the readiness probe drops the unreachable server from the usable list")
    #expect(
      environment.credentialedChatServers().contains { $0.id == offline.id },
      "it stays credentialed, so a new chat opens the composer instead of pairing")
  }
}
