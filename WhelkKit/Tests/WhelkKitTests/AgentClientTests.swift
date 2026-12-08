import Foundation
import Testing

@testable import WhelkKit

@Suite("WhelkKit agent client")
struct AgentClientTests {
  private func stubbedSession(host: String, responses: [StubURLProtocol.StubResponse]) -> URLSession
  {
    StubURLProtocol.register(host: host, responses: responses)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  @Test("agents decodes the list with name, mascot and workspaces")
  func agentsDecode() async throws {
    let host = "agents-list.local"
    let json = """
      {"agents":[
        {"id":"tuck","name":"Tuck","mascot":"crab","soul":"Be careful.","workspaces":["/w"],
         "created_at":1700000000,"updated_at":1700000001},
        {"id":"scout","name":"Scout"}
      ]}
      """
    let session = stubbedSession(host: host, responses: [.http(status: 200, body: Data(json.utf8))])
    let agents = try await AgentClient.agents(
      baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    #expect(agents.count == 2)
    #expect(agents[0].id == "tuck")
    #expect(agents[0].mascot == "crab")
    #expect(agents[0].workspaces == ["/w"])
    #expect(agents[1].name == "Scout" && agents[1].soul == "")
  }

  @Test("openConversation returns the session id")
  func openConversation() async throws {
    let host = "agents-conv.local"
    let session = stubbedSession(
      host: host, responses: [.http(status: 200, body: Data(#"{"session_id":"ses_7"}"#.utf8))])
    let id = try await AgentClient.openConversation(
      id: "tuck", baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    #expect(id == "ses_7")
  }

  @Test("habits decode the cadence and the last outcome")
  func habitsDecode() async throws {
    let host = "agents-habits.local"
    let json = """
      {"habits":[
        {"id":"morning","agent":"tuck","prompt":"what is due",
         "cadence":{"every":"daily","minute_of_day":480},"offset_minutes":-60,
         "paused":false,"created_at":1700000000,"last_run_at":1700086400,"last_outcome":"posted"}
      ]}
      """
    let session = stubbedSession(host: host, responses: [.http(status: 200, body: Data(json.utf8))])
    let habits = try await AgentClient.habits(
      id: "tuck", baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    #expect(habits.count == 1)
    #expect(habits[0].cadence.every == "daily")
    #expect(habits[0].cadence.minuteOfDay == 480)
    #expect(habits[0].lastOutcome == "posted")
  }

  @Test("addMemory decodes the stored entry")
  func addMemory() async throws {
    let host = "agents-mem.local"
    let session = stubbedSession(
      host: host,
      responses: [.http(status: 200, body: Data(#"{"id":4,"text":"a fact","tags":[]}"#.utf8))])
    let entry = try await AgentClient.addMemory(
      id: "tuck", text: "a fact", baseURL: URL(string: "http://\(host):41235")!, token: nil,
      urlSession: session)
    #expect(entry.id == 4 && entry.text == "a fact")
  }

  @Test("pauseHabit reads back both paused and resumed")
  func pauseHabitBothDirections() async throws {
    let pausedHost = "agents-pause.local"
    let pausedSession = stubbedSession(
      host: pausedHost,
      responses: [
        .http(
          status: 200,
          body: Data(
            #"{"id":"morning","agent":"tuck","prompt":"p","cadence":{"every":"daily"},"paused":true}"#
              .utf8))
      ])
    let paused = try await AgentClient.pauseHabit(
      id: "tuck", habit: "morning", paused: true,
      baseURL: URL(string: "http://\(pausedHost):41235")!, token: nil, urlSession: pausedSession)
    #expect(paused.paused == true)

    let resumedHost = "agents-resume.local"
    let resumedSession = stubbedSession(
      host: resumedHost,
      responses: [
        .http(
          status: 200,
          body: Data(
            #"{"id":"morning","agent":"tuck","prompt":"p","cadence":{"every":"daily"},"paused":false}"#
              .utf8))
      ])
    let resumed = try await AgentClient.pauseHabit(
      id: "tuck", habit: "morning", paused: false,
      baseURL: URL(string: "http://\(resumedHost):41235")!, token: nil, urlSession: resumedSession)
    #expect(resumed.paused == false)
  }

  @Test("forgetMemory returns the removed entry ids")
  func forgetMemory() async throws {
    let host = "agents-forget.local"
    let session = stubbedSession(
      host: host, responses: [.http(status: 200, body: Data(#"{"removed":[4]}"#.utf8))])
    let removed = try await AgentClient.forgetMemory(
      id: "tuck", entry: 4, baseURL: URL(string: "http://\(host):41235")!, token: nil,
      urlSession: session)
    #expect(removed == [4])
  }

  @Test("agents surfaces an unreadable answer as an error, not an empty list")
  func agentsUnreadable() async throws {
    let host = "agents-bad.local"
    let session = stubbedSession(
      host: host, responses: [.http(status: 200, body: Data("not json".utf8))])
    await #expect(throws: AdapterError.self) {
      _ = try await AgentClient.agents(
        baseURL: URL(string: "http://\(host):41235")!, token: nil, urlSession: session)
    }
  }
}
