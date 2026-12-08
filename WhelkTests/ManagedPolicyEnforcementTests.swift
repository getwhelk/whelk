import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

final class ManagedPolicyStubProtocol: URLProtocol {
  nonisolated(unsafe) static var answers: [(status: Int, body: String)] = []
  static let lock = NSLock()
  static let host = "managed-policy.local"

  static func answer(_ status: Int, _ body: String) {
    lock.withLock { answers = [(status, body)] }
  }

  override class func canInit(with request: URLRequest) -> Bool {
    request.url?.host == host
  }

  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    guard let url = request.url, url.path == "/enterprise/policy" else {
      client?.urlProtocol(self, didFailWithError: URLError(.badURL))
      return
    }
    let answer = Self.lock.withLock { Self.answers.first ?? (404, "") }
    let response = HTTPURLResponse(
      url: url, statusCode: answer.status, httpVersion: "HTTP/1.1", headerFields: nil)!
    client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: Data(answer.body.utf8))
    client?.urlProtocolDidFinishLoading(self)
  }

  override func stopLoading() {}
}

@Suite("Managed policy enforcement", .serialized)
@MainActor
struct ManagedPolicyEnforcementTests {
  private struct Fixture {
    let root: [String: Any]

    var roots: [TrustedRoot] {
      (root["roots"] as? [[String: Any]] ?? []).map {
        TrustedRoot(
          kid: $0["kid"] as? String ?? "", publicKeyHex: $0["public_key_hex"] as? String ?? "")
      }
    }

    func envelope(_ name: String) -> String { root[name] as? String ?? "" }
  }

  private func fixture() throws -> Fixture {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json")
    return Fixture(
      root: try #require(
        try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]))
  }

  private var stubSession: URLSession {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [ManagedPolicyStubProtocol.self]
    return URLSession(configuration: config)
  }

  private func environment(_ fixture: Fixture) async -> AppEnvironment {
    let store = TeamPolicyStore(
      defaults: UserDefaults(suiteName: "app.whelk.tests.managed-\(UUID())")!,
      roots: fixture.roots)
    let environment = AppEnvironment(inMemory: true, policies: store)
    await environment.recordOpened()
    environment.applyRoster([
      (
        url: URL(string: "http://\(ManagedPolicyStubProtocol.host):41235")!, token: "hub-token",
        name: "Hub", kind: .whelkHub, workspace: nil
      )
    ])
    return environment
  }

  private func managed(_ fixture: Fixture) async -> AppEnvironment {
    let environment = await environment(fixture)
    ManagedPolicyStubProtocol.answer(200, fixture.envelope("signed"))
    await environment.refreshManagedPolicy(urlSession: stubSession)
    return environment
  }

  @Test("a server with no Enterprise module leaves the policy as it was")
  func noModuleKeepsTodaysBehavior() async throws {
    let environment = await environment(try fixture())
    ManagedPolicyStubProtocol.answer(404, "not found")
    await environment.refreshManagedPolicy(urlSession: stubSession)

    #expect(environment.managedPolicy == nil)
    #expect(environment.teamPolicy == unmanagedPolicy())
    #expect(environment.canEditServers)
    #expect(environment.cappedRung(nil) == nil)
  }

  @Test("a tampered answer keeps the last good policy")
  func tamperedAnswerKeepsTheLastGoodPolicy() async throws {
    let fixture = try fixture()
    let environment = await managed(fixture)
    let adopted = try #require(environment.managedPolicy)
    #expect(adopted.org == "acme")

    ManagedPolicyStubProtocol.answer(200, fixture.envelope("tampered"))
    await environment.refreshManagedPolicy(urlSession: stubSession)
    #expect(environment.managedPolicy == adopted)

    ManagedPolicyStubProtocol.answer(404, "")
    await environment.refreshManagedPolicy(urlSession: stubSession)
    #expect(environment.managedPolicy == adopted)
  }

  @Test("the server lock blocks an edit")
  func lockBlocksAnEdit() async throws {
    let fixture = try fixture()
    let environment = await environment(fixture)
    let studio = URL(string: "http://studio.local:1234")!
    #expect(environment.serverEditRefusal(kind: .openAICompat, url: studio, existing: nil) == nil)

    ManagedPolicyStubProtocol.answer(200, fixture.envelope("signed"))
    await environment.refreshManagedPolicy(urlSession: stubSession)

    #expect(!environment.canEditServers)
    let refusal = try #require(
      environment.serverEditRefusal(
        kind: .openAICompat, url: studio,
        existing: ServerConfig(name: "Studio", baseURL: studio, kind: .openAICompat)))
    #expect(refusal.contains("acme"))
  }

  @Test("the cloud kill switch refuses a cloud send and add, and allows a local server")
  func cloudKillSwitch() async throws {
    let environment = await managed(try fixture())
    let cloud = ServerConfig(
      name: "Claude", baseURL: URL(string: "https://cloud.invalid")!, kind: .anthropic)
    let local = ServerConfig(
      name: "Studio", baseURL: URL(string: "http://studio.local:1234")!, kind: .openAICompat)
    try environment.servers.save(cloud)
    let conversation = try environment.conversations.createConversation()
    let request = ChatRequest(model: "claude", messages: [ChatMessage(role: .user, content: "hi")])

    await #expect(throws: AppEnvironment.CloudModelsOff.self) {
      try await environment.run(
        .run(cloud, request, nil), in: conversation.id, options: .init(userText: "hi"))
    }
    #expect(try await environment.currentTranscript(for: conversation.id).messages.isEmpty)
    #expect(environment.cloudRefusal(for: cloud)?.userMessage.contains("Claude") == true)
    #expect(environment.cloudRefusal(for: local) == nil)

    if case .run(let placed, _, _) = try environment.placeAutomatic(request, task: .general) {
      #expect(placed.kind != .anthropic)
    }
    let added = environment.applyRoster([
      (
        url: URL(string: "https://other.invalid")!, token: nil, name: nil, kind: .anthropic,
        workspace: nil
      )
    ])
    #expect(added.added == 0)
    #expect(
      environment.serverEditRefusal(
        kind: .anthropic, url: URL(string: "https://other.invalid")!, existing: nil) != nil)
  }

  @Test("the cloud kill switch refuses an OpenAI-compatible server at a cloud host")
  func cloudKillSwitchByHost() async throws {
    let environment = await managed(try fixture())
    let hostedURL = URL(string: "https://api.openai.com/v1")!
    let hosted = ServerConfig(name: "OpenAI", baseURL: hostedURL, kind: .openAICompat)
    try environment.servers.save(hosted)
    let conversation = try environment.conversations.createConversation()
    let request = ChatRequest(model: "gpt", messages: [ChatMessage(role: .user, content: "hi")])

    await #expect(throws: AppEnvironment.CloudModelsOff.self) {
      try await environment.run(
        .run(hosted, request, nil), in: conversation.id, options: .init(userText: "hi"))
    }
    #expect(environment.cloudRefusal(for: hosted)?.userMessage.contains("OpenAI") == true)
    #expect(!environment.allowsServer(hosted))
    let added = environment.applyRoster([
      (url: hostedURL, token: nil, name: nil, kind: .openAICompat, workspace: nil)
    ])
    #expect(added.added == 0)
    #expect(
      environment.serverEditRefusal(kind: .openAICompat, url: hostedURL, existing: nil) != nil)
  }

  @Test("the connector allowlist filters the connectors")
  func connectorAllowlist() async throws {
    let environment = await managed(try fixture())
    #expect(environment.allowsConnector("github"))
    #expect(!environment.allowsConnector("slack"))
    #expect(environment.connectorNotice?.contains("acme") == true)
  }

  @Test("the autonomy ceiling caps the rung a Work session sends")
  func ceilingCapsTheRung() async throws {
    let environment = await managed(try fixture())
    #expect(environment.cappedRung(.networkOnly) == .writes)
    #expect(environment.cappedRung(.leavesWorkspace) == .writes)
    #expect(environment.cappedRung(nil) == .writes)
    #expect(environment.cappedRung(.everyAction) == .everyAction)
    #expect(!environment.allowsRung(.networkOnly))
    #expect(environment.allowsRung(.writes))
  }

  @Test("retention prunes an old conversation and keeps a new one")
  func retentionPrunes() async throws {
    let fixture = try fixture()
    let environment = await environment(fixture)
    let now = Date()
    let old = try environment.conversations.createConversation(
      title: "Old", createdAt: now.addingTimeInterval(-40 * 86_400))
    let new = try environment.conversations.createConversation(title: "New", createdAt: now)

    ManagedPolicyStubProtocol.answer(200, fixture.envelope("signed"))
    await environment.refreshManagedPolicy(urlSession: stubSession)

    #expect(try environment.conversations.conversation(id: old.id) == nil)
    #expect(try environment.conversations.conversation(id: new.id) != nil)
    #expect(environment.retentionNotice?.contains("30") == true)
  }
}
