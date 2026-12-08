import Foundation
import Testing

@testable import WhelkKit

@Suite("Private network enrollment")
struct OverlayEnrollmentTests {
  private func body() -> [String: Any] {
    [
      "address": "100.64.0.2",
      "prefix": "100.64.0.0/10",
      "server_public_key": "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
      "server_endpoint": "server.example:51820",
      "config": "[Interface]\nAddress = 100.64.0.2/10\n",
    ]
  }

  @Test("a full answer reads back")
  func fullAnswer() {
    let answer = OverlayEnrollment.answer(from: body())
    #expect(answer?.address == "100.64.0.2")
    #expect(answer?.serverEndpoint == "server.example:51820")
  }

  @Test("an answer missing the address is not an enrollment")
  func missingAddress() {
    var partial = body()
    partial.removeValue(forKey: "address")
    #expect(OverlayEnrollment.answer(from: partial) == nil)
  }

  @Test("an answer missing the server's key is not an enrollment")
  func missingServerKey() {
    var partial = body()
    partial.removeValue(forKey: "server_public_key")
    #expect(
      OverlayEnrollment.answer(from: partial) == nil,
      "a tunnel with no peer key would be brought up and answer nothing")
  }

  @Test("the server's own reason is what the reader is shown")
  func serverReason() {
    let said = OverlayEnrollment.sentence(from: [
      "error": "that is not a WireGuard public key: it must be 44 characters of base64"
    ])
    #expect(said.contains("44 characters of base64"))
  }

  @Test("a refusal with no reason still says something actionable")
  func noReason() {
    #expect(!OverlayEnrollment.sentence(from: [:]).isEmpty)
  }
}

@Suite("Private network key")
struct OverlayKeyTests {
  private final class Memory: SecretStore, @unchecked Sendable {
    var held: [String: String] = [:]
    func secret(for key: String) throws -> String? { held[key] }
    func setSecret(_ value: String?, for key: String) throws {
      if let value { held[key] = value } else { held.removeValue(forKey: key) }
    }
  }

  @Test("a minted key is thirty-two bytes of base64, which is what WireGuard takes")
  func shape() throws {
    let key = try OverlayKey.generate()
    #expect(key.count == 44)
    #expect(key.hasSuffix("="))
    #expect(Data(base64Encoded: key)?.count == 32)
  }

  @Test("the key is minted once and read back after")
  func stable() throws {
    let store = Memory()
    let first = try OverlayKey.loadOrCreate(in: store)
    #expect(try OverlayKey.loadOrCreate(in: store) == first)
  }

  @Test("forgetting the key mints a new one next time")
  func forgets() throws {
    let store = Memory()
    let first = try OverlayKey.loadOrCreate(in: store)
    try OverlayKey.forget(in: store)
    #expect(try OverlayKey.loadOrCreate(in: store) != first)
  }

  @Test("the device identifier is stable across reads")
  func device() throws {
    let store = Memory()
    let first = try OverlayKey.deviceIdentifier(in: store)
    #expect(try OverlayKey.deviceIdentifier(in: store) == first)
  }
}
