import Testing

@testable import WhelkKit

@Suite("Agent-server bearer-token slot")
struct AgentServerSecretTests {

  @Test("store then load returns the token bound to its host; clear removes it")
  func roundTrip() throws {
    let secret = AgentServerSecret(secrets: InMemorySecretStore())
    #expect(try secret.load() == nil)

    try secret.store("tok_abc", forHost: "http://gpu-box:41234")
    let bound = try #require(try secret.load())
    #expect(bound.token == "tok_abc")
    #expect(bound.host == "http://gpu-box:41234")

    try secret.clear()
    #expect(try secret.load() == nil)
  }

  @Test("storing nil clears the slot")
  func storeNilClears() throws {
    let secret = AgentServerSecret(secrets: InMemorySecretStore())
    try secret.store("tok_abc", forHost: "http://gpu-box:41234")
    try secret.store(nil, forHost: "http://gpu-box:41234")
    #expect(try secret.load() == nil)
  }

  @Test("re-binding to a new host replaces the old token")
  func rebindReplaces() throws {
    let secret = AgentServerSecret(secrets: InMemorySecretStore())
    try secret.store("tok_a", forHost: "http://a:41234")
    try secret.store("tok_b", forHost: "http://b:41234")
    let bound = try #require(try secret.load())
    #expect(bound.host == "http://b:41234")
    #expect(bound.token == "tok_b")
  }
}
