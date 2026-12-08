import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite("Whelk Server task routes")
struct ModelRouterTests {

  private func server(_ id: String, models: [String], defaultModel: String? = nil) -> ServerConfig {
    ServerConfig(
      id: ServerID(id),
      name: id,
      baseURL: URL(string: "http://\(id).local:1234")!,
      defaultModel: defaultModel,
      cachedModels: models.map { ModelInfo(id: $0) }
    )
  }

  @Test("on a Whelk Server the task pin is the server's own route")
  func aWhelkServerRoutes() {
    var hub = server("hub", models: ["box/qwen3"])
    hub.kind = .whelkHub
    let servers = [server("srv-a", models: ["fast"]), hub]

    let routed = ModelRouter.serverRoute(task: .research, servers: servers)
    #expect(routed?.serverID == ServerID("hub"))
    #expect(
      routed?.model == "whelk/research",
      "the server resolves the route; the client stops choosing the hardware")
  }

  @Test("without a Whelk Server there is no server route")
  func noHubNoRoute() {
    let servers = [server("srv-a", models: ["fast"])]
    #expect(ModelRouter.serverRoute(task: .code, servers: servers) == nil)
  }

  @Test("the task menu lists every task the core knows, in its order")
  func everyTaskIsListed() {
    #expect(RouterTask.allCases == [.general, .code, .research])
    #expect(RouterTask.allCases.map(\.id) == ["general", "code", "research"])
  }
}
