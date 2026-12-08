import Foundation
import Testing

@testable import WhelkKit

@Suite("Server health and model management")
struct ServerHealthTests {
  private let app = """
    {"name":"whelk-hub","version":"2026.10.12","protocol":7,"channel":"beta",
     "model_ready":true,"model":"acme/coder-7b",
     "disk":{"models_bytes":4000000000,"free_bytes":90000000000,"budget_bytes":10000000000}}
    """

  @Test("the app answer decodes into the health facts")
  func parsesApp() throws {
    let health = try #require(ServerHealth.parse(body: app))
    #expect(health.version == "2026.10.12")
    #expect(health.channel == "beta")
    #expect(health.modelReady)
    #expect(health.model == "acme/coder-7b")
    #expect(health.disk?.modelsBytes == 4_000_000_000)
    #expect(health.disk?.budgetRemainingBytes == 6_000_000_000)
  }

  @Test("a server with no budget reports none, and a gap survives")
  func noBudgetAndGap() throws {
    let health = try #require(
      ServerHealth.parse(
        body:
          #"{"version":"1","protocol":7,"model_ready":false,"model_gap":"No model is loaded.","disk":{"models_bytes":0,"free_bytes":5,"budget_bytes":null}}"#
      ))
    #expect(!health.modelReady)
    #expect(health.modelGap == "No model is loaded.")
    #expect(health.disk?.budgetBytes == nil)
  }

  @Test("an answer without a protocol is not a Whelk Server")
  func refusesForeignAnswer() {
    #expect(ServerHealth.parse(body: #"{"status":"ok"}"#) == nil)
    #expect(ServerHealth.parse(body: "not json") == nil)
  }

  @Test("an unreachable server reads as a sentence and may be locked, never a raw error")
  func downIsASentence() {
    let state = ServerHealthState.down(.network(.cannotConnectToHost, description: "refused"))
    #expect(state.mayBeLocked)
    let sentence = state.sentence ?? ""
    #expect(!sentence.isEmpty)
    #expect(!sentence.contains("URLError"))
    #expect(!ServerHealthState.down(.http(status: 401, serverMessage: nil)).mayBeLocked)
  }

  @Test("the model list decodes pulled models, the SHA check, pulls and the active model")
  func parsesStore() throws {
    let report = try #require(
      ModelStoreReport.parse(
        body: """
          {"root":"/m","models":[
            {"repo":"acme/coder-7b","commit":"0123456789abcdef","license":"apache-2.0",
             "files":[{"path":"a.gguf","size":3,"sha256":"aa"},{"path":"b","size":1,"sha256":"bb"}],"pulled_at":1},
            {"repo":"acme/other","commit":"fedcba9876543210",
             "files":[{"path":"a.gguf","size":5,"sha256":"aa"},{"path":"b","size":1}],"pulled_at":2}],
           "pulls":[{"repo":"acme/new","revision":"main","state":"running","bytes_done":25,"bytes_total":100}],
           "host":{"state":"ready","model":"acme/coder-7b:Q4_K_M"},"certified":{}}
          """))
    #expect(report.models.count == 2)
    #expect(report.models[0].verified)
    #expect(report.models[0].totalBytes == 4)
    #expect(report.models[0].shortCommit == "0123456789ab")
    #expect(!report.models[1].verified)
    #expect(report.pulls[0].fraction == 0.25)
    #expect(report.pulls[0].state == .running)
    #expect(report.isActive(report.models[0]))
    #expect(!report.isActive(report.models[1]))
  }

  @Test("only a refusal from the admin route marks a member device")
  func operatorGate() {
    #expect(ServerModelsClient.notOperatorStatuses == [401, 403, 404])
  }

  @Test("the pull body, the remove path and the budget body match the admin routes")
  func requestShapes() {
    #expect(
      ServerModelsClient.pullBody(repo: "acme/new", quant: "Q4_K_M")
        == #"{"quant":"Q4_K_M","repo":"acme/new"}"#)
    #expect(ServerModelsClient.pullBody(repo: "acme/new", quant: "").contains("quant") == false)
    #expect(ServerModelsClient.removePath(repo: "acme/new") == "admin/models/acme/new")
  }

  @Test("the update answer decodes, and a missing flag is not an answer")
  func parsesUpdate() throws {
    let nudge = try #require(
      ServerUpdateStatus.parse(
        body: #"{"current":"2026.10.12","latest":"2026.11.0","available":true,"auto_update":false}"#
      ))
    #expect(nudge.available)
    #expect(nudge.latest == "2026.11.0")
    #expect(!nudge.autoUpdate)
    let quiet = try #require(
      ServerUpdateStatus.parse(
        body: #"{"latest":"2026.10.12","available":false,"auto_update":true,"reason":"x"}"#))
    #expect(!quiet.available)
    #expect(quiet.autoUpdate)
    #expect(ServerUpdateStatus.parse(body: "{}") == nil)
  }
}

@Suite("Connector setup")
struct ConnectorSetupTests {
  private let list = """
    {"node_present":false,"connectors":[
     {"id":"web_search","display_name":"Web search","badged":true,"flow":"settings",
      "checkable":true,"state":"needs_setup","reason":null,"needs_node":false,
      "guide":["Run SearXNG."],
      "fields":[
       {"setting":"WHELK_WEB_SEARCH_PROVIDER","label":"Provider","secret":false,
        "placeholder":"","choices":["searxng","cloudflare"],"set":true},
       {"setting":"WHELK_CLOUDFLARE_WEBSEARCH_TOKEN","label":"Token","secret":true,
        "placeholder":"","choices":[],"set":true}]},
     {"id":"browser","display_name":"Browser","badged":false,"flow":"browser",
      "checkable":false,"state":"broken","reason":"Node is missing.","needs_node":true,
      "guide":[],"fields":[]}]}
    """

  @Test("the connector list decodes fields, flow and state")
  func parsesList() throws {
    let parsed = try #require(ConnectorSetupList.parse(body: list))
    #expect(!parsed.nodePresent)
    let web = parsed.connectors[0]
    #expect(web.badged && web.checkable)
    #expect(web.state == .needsSetup)
    #expect(web.fields[0].choices == ["searxng", "cloudflare"])
    #expect(web.fields[1].secret && web.fields[1].isSet)
    let browser = parsed.connectors[1]
    #expect(browser.flow == .browser && browser.needsNode)
    #expect(browser.reason == "Node is missing.")
  }

  @Test("a blank secret is never sent, a typed one is")
  func skipsBlankSecret() throws {
    let web = try #require(ConnectorSetupList.parse(body: list)).connectors[0]
    let blank = ConnectorSetupClient.changes(
      for: web,
      edited: ["WHELK_WEB_SEARCH_PROVIDER": "cloudflare", "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN": " "])
    #expect(blank == ["WHELK_WEB_SEARCH_PROVIDER": "cloudflare"])
    let typed = ConnectorSetupClient.changes(
      for: web, edited: ["WHELK_CLOUDFLARE_WEBSEARCH_TOKEN": "abc"])
    #expect(typed == ["WHELK_CLOUDFLARE_WEBSEARCH_TOKEN": "abc"])
  }

  @Test("the settings answer yields only the values the server shows")
  func readsSettingValues() {
    let body = """
      {"settings":[{"name":"A","value":"1"},{"name":"B","value":null,"secret":true}]}
      """
    #expect(ConnectorSetupClient.settingValues(body: body) == ["A": "1"])
  }

  @Test("an MCP server row decodes and the add body omits a blank bearer")
  func mcpRows() throws {
    let rows = try #require(
      AdminMcpServer.parse(
        body:
          #"{"servers":[{"id":"s","url":"https://s/mcp","seats":true,"has_bearer":true,"healthy":false,"problem":"timeout"}]}"#
      ))
    #expect(rows[0].seats && rows[0].hasBearer && rows[0].problem == "timeout")
    let body = ConnectorSetupClient.addBody(
      id: "s", url: "https://s/mcp", bearer: " ", seats: false)
    #expect(!body.contains("bearer"))
  }
}
