import Testing
import WhelkCore

@testable import Whelk

@Suite("Server readiness parity")
struct ServerReadinessParityTests {
  private func hub(_ status: UInt16, _ body: String, credential: Bool) -> ReadinessProbe {
    ReadinessProbe(
      kind: "whelk_daemon", hasCredential: credential, status: status, body: body, modelCount: 0,
      reachedFallback: false)
  }

  private let readyBody =
    #"{"protocol":1,"version":"2026.10.0","channel":"nightly","model_ready":true,"model":"llama/x"}"#

  @Test("a reachable, authenticated hub with a model is usable")
  func reachableAuthenticatedHubIsUsable() {
    let verdict = evaluateServer(probe: hub(200, readyBody, credential: true))
    #expect(verdict.usable)
    #expect(verdict.state == .usable)
    #expect(verdict.model == "llama/x")
  }

  @Test("a tokenless hub is never usable")
  func tokenlessHubIsNotUsable() {
    let verdict = evaluateServer(probe: hub(200, readyBody, credential: false))
    #expect(!verdict.usable)
    #expect(verdict.state == .unauthenticated)
  }

  @Test("a hub that answers 401 is unauthenticated")
  func hub401IsUnauthenticated() {
    let verdict = evaluateServer(probe: hub(401, "", credential: true))
    #expect(!verdict.usable)
    #expect(verdict.state == .unauthenticated)
  }

  @Test("a hub with no model is not usable")
  func hubWithNoModelIsNotUsable() {
    let verdict = evaluateServer(
      probe: hub(200, #"{"protocol":1,"model_ready":false}"#, credential: true))
    #expect(!verdict.usable)
    #expect(verdict.state == .noModel)
  }

  @Test("an unreachable server is not usable")
  func unreachableServerIsNotUsable() {
    let verdict = evaluateServer(probe: hub(0, "", credential: true))
    #expect(!verdict.usable)
    #expect(!verdict.reachable)
    #expect(verdict.state == .unreachable)
  }

  @Test("an OpenAI endpoint is usable once it lists a model")
  func openAiEndpointWithModelsIsUsable() {
    let probe = ReadinessProbe(
      kind: "openai_compat", hasCredential: true, status: 200, body: "", modelCount: 3,
      reachedFallback: false)
    #expect(evaluateServer(probe: probe).usable)
  }

  @Test("an OpenAI endpoint with no listed model is not usable")
  func openAiEndpointWithoutModelsIsNotUsable() {
    let probe = ReadinessProbe(
      kind: "openai_compat", hasCredential: true, status: 200, body: "", modelCount: 0,
      reachedFallback: false)
    #expect(!evaluateServer(probe: probe).usable)
  }

  @Test("an on-device model is always usable")
  func onDeviceIsAlwaysUsable() {
    let probe = ReadinessProbe(
      kind: "on_device", hasCredential: false, status: 0, body: "", modelCount: 0,
      reachedFallback: false)
    #expect(evaluateServer(probe: probe).usable)
  }
}
