import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Opening route")
struct OpeningRouteTests {

  private func server(
    id: String = "s1",
    name: String = "Studio",
    kind: ServerKind = .openAICompat,
    defaultModel: String? = nil,
    cached: [ModelInfo] = []
  ) -> ServerConfig {
    ServerConfig(
      id: ServerID(id),
      name: name,
      baseURL: URL(string: "http://192.168.1.10:1234")!,
      kind: kind,
      defaultModel: defaultModel,
      cachedModels: cached
    )
  }

  private func sentence(
    _ server: ServerConfig?,
    armedAt: String? = nil,
    boundModel: String? = nil,
    lastUsedModel: String? = nil,
    automaticRouting: Bool = false,
    onlyOnDevice: Bool = false,
    isArmed: Bool = false
  ) -> String {
    OpeningRoute.sentence(
      armedAt: armedAt, server: server, boundModel: boundModel,
      lastUsedModel: lastUsedModel, automaticRouting: automaticRouting,
      onlyOnDevice: onlyOnDevice, isArmed: isArmed)
  }

  @Test("the conversation's own server wins over the last used and the first")
  func boundServerWins() {
    let roster = [server(id: "first", name: "First"), server(id: "bound", name: "Bound")]
    let resolved = OpeningRoute.server(
      bound: ServerID("bound"), lastUsed: "first", in: roster)
    #expect(resolved?.name == "Bound")
  }

  @Test("with no bound server the last used one wins over the first")
  func lastUsedWins() {
    let roster = [server(id: "first", name: "First"), server(id: "recent", name: "Recent")]
    let resolved = OpeningRoute.server(bound: nil, lastUsed: "recent", in: roster)
    #expect(resolved?.name == "Recent")
  }

  @Test("with neither, the first in the roster answers")
  func firstIsTheFallback() {
    let roster = [server(id: "first", name: "First"), server(id: "other", name: "Other")]
    #expect(OpeningRoute.server(bound: nil, lastUsed: nil, in: roster)?.name == "First")
  }

  @Test("with neither, Whelk Server, then a runtime, then the device, then the cloud")
  func automaticOrderFollowsTheTiers() {
    let cloud = server(id: "cloud", name: "Cloud", kind: .anthropic)
    let device = server(id: "device", name: "Device", kind: .onDevice)
    let runtime = server(id: "runtime", name: "Runtime", kind: .openAICompat)
    let hub = server(id: "hub", name: "Hub", kind: .whelkHub)

    #expect(ModelRouter.preferredServer(among: [cloud, device, runtime, hub])?.name == "Hub")
    #expect(ModelRouter.preferredServer(among: [cloud, device, runtime])?.name == "Runtime")
    #expect(ModelRouter.preferredServer(among: [cloud, device])?.name == "Device")
    #expect(ModelRouter.preferredServer(among: [cloud])?.name == "Cloud")
    #expect(
      OpeningRoute.server(bound: nil, lastUsed: nil, in: [cloud, device, runtime])?.name
        == "Runtime")
  }

  @Test("a bound server that is no longer in the roster falls back rather than vanishing")
  func aStaleBindingFallsBack() {
    let roster = [server(id: "kept", name: "Kept")]
    let resolved = OpeningRoute.server(bound: ServerID("deleted"), lastUsed: nil, in: roster)
    #expect(resolved?.name == "Kept")
  }

  @Test("an empty roster resolves to nothing")
  func anEmptyRosterResolvesToNothing() {
    #expect(OpeningRoute.server(bound: ServerID("s1"), lastUsed: "s1", in: []) == nil)
  }

  @Test("no server asks for one rather than naming one")
  func noServerAsksForOne() {
    #expect(
      sentence(nil) == "Add a server in Settings, and this conversation has somewhere to go.")
  }

  @Test("automatic routing names neither the model nor the machine")
  func automaticRoutingDoesNotName() {
    let line = sentence(
      server(name: "Studio", defaultModel: "gemma-4"), lastUsedModel: "qwen3-30b",
      automaticRouting: true)
    #expect(line == "Automatic routing picks where this goes when you send.")
    #expect(!line.contains("Studio"))
    #expect(!line.contains("gemma-4"))
    #expect(!line.contains("qwen3-30b"))
  }

  @Test("a pinned conversation is not promised automatic routing it will not do")
  func aPinnedConversationIsNotPromisedAutomaticRouting() {
    let pinned = automaticRoutingApplies(settingIsAutomatic: true, conversationPinned: true)
    #expect(!pinned, "a chosen model decides the turn, so the setting does not apply")
    let line = sentence(
      server(name: "Studio", defaultModel: "gemma-4"), boundModel: "qwen3-30b",
      automaticRouting: pinned)
    #expect(
      line != "Automatic routing picks where this goes when you send.",
      "the notice promised routing the send path refuses")
    #expect(line.contains("qwen3-30b"), "it names the model the turn will actually use")
  }

  @Test("on-device only names no network server, because the turn would be refused")
  func onDeviceOnlyDoesNotNameANetworkServer() {
    let line = sentence(server(name: "Studio", defaultModel: "gemma-4"), onlyOnDevice: true)
    #expect(!line.contains("Studio"))
    #expect(!line.contains("gemma-4"))
    #expect(line.contains("stay on this device"))
  }

  @Test("on-device only still names the on-device row, which the turn does reach")
  func onDeviceOnlyNamesTheOnDeviceRow() {
    let line = sentence(
      server(name: "Apple Intelligence", kind: .onDevice, defaultModel: "afm"),
      onlyOnDevice: true)
    #expect(line == "afm on Apple Intelligence answers here.")
  }

  @Test("a backed conversation names the harness rather than a chat server")
  func armedNamesTheHarness() {
    let line = sentence(
      server(name: "Studio", defaultModel: "gemma-4"), armedAt: "pi.local · Whelk Server")
    #expect(line == "pi.local · Whelk Server answers here.")
    #expect(!line.contains("Studio"))
  }

  @Test("the backend wins over routing, because the router is not on that path at all")
  func armedWinsOverRouting() {
    let line = sentence(server(name: "Studio"), armedAt: "pi.local", automaticRouting: true)
    #expect(line == "pi.local answers here.")
  }

  @Test("a backed conversation with nothing known names no host")
  func armedWithNoDetail() {
    let line = sentence(server(name: "Studio"), armedAt: nil, isArmed: true)
    #expect(line == "This conversation answers here.")
  }

  @Test("an empty roster is told to add a server, even with routing on")
  func emptyRosterBeatsRouting() {
    #expect(
      sentence(nil, automaticRouting: true)
        == "Add a server in Settings, and this conversation has somewhere to go.")
  }

  @Test("an empty roster is told to add a server, even with the on-device preference")
  func emptyRosterBeatsOnDeviceOnly() {
    #expect(
      sentence(nil, onlyOnDevice: true)
        == "Add a server in Settings, and this conversation has somewhere to go.")
  }

  @Test("routing wins over the on-device preference, because this device cannot know")
  func routingBeatsOnDeviceOnly() {
    let line = sentence(server(name: "Studio"), automaticRouting: true, onlyOnDevice: true)
    #expect(line == "Automatic routing picks where this goes when you send.")
  }

  @Test("the conversation's own model wins, then the server default, then the last used")
  func modelPrecedence() {
    let configured = server(defaultModel: "gemma-4", cached: [ModelInfo(id: "cached")])
    #expect(
      sentence(configured, boundModel: "bound-model", lastUsedModel: "last")
        == "bound-model on Studio answers here.")
    #expect(sentence(configured, lastUsedModel: "last") == "gemma-4 on Studio answers here.")
    #expect(
      sentence(server(cached: [ModelInfo(id: "cached")]), lastUsedModel: "last")
        == "last on Studio answers here.")
  }

  @Test("a cached model is used when nothing else names one")
  func aCachedModelIsTheLastResort() {
    #expect(
      sentence(server(cached: [ModelInfo(id: "qwen3-30b")]))
        == "qwen3-30b on Studio answers here.")
  }

  @Test("a server whose models are unknown says so rather than guessing")
  func anUnrefreshedServerSaysSo() {
    let line = sentence(server())
    #expect(line == "Studio has no model yet. Choose one to start.")
  }

  @Test("every sentence keeps the voice: no em dash and no exclamation")
  func theCopyKeepsTheVoice() {
    let all = [
      sentence(nil),
      sentence(server(), automaticRouting: true),
      sentence(server(), armedAt: "pi.local · Whelk Server"),
      sentence(server(), onlyOnDevice: true),
      sentence(server()),
      sentence(server(defaultModel: "gemma-4")),
    ]
    for line in all {
      #expect(!line.contains("—"), "an em dash reached a user-visible string: \(line)")
      #expect(!line.contains("!"), "an exclamation mark reached a user-visible string: \(line)")
    }
  }
}
