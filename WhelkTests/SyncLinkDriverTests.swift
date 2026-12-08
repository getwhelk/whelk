import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite(.serialized)
struct SyncLinkDriverTests {
  private let base = URL(string: "http://sync-engine.local:41235")!

  private func session() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [SyncStubProtocol.self]
    return URLSession(configuration: configuration)
  }

  @Test func twoDevicesShowOneCodeAndMoveTheKey() async throws {
    SyncStubProtocol.reset()
    let syncKey = Data(repeating: 9, count: 32)
    let base = self.base

    let holder = try await SyncLinkDriver.holderOffer(
      baseURL: base, token: "tok", urlSession: session())
    let id = holder.id

    async let joinerSide: (code: String, key: Data) = {
      let joiner = try await SyncLinkDriver.joinerBegin(
        baseURL: base, token: "tok", id: id, urlSession: session())
      let code = try await SyncLinkDriver.joinerCode(
        joiner, baseURL: base, token: "tok", urlSession: session())
      let key = try await SyncLinkDriver.joinerReceive(
        joiner, baseURL: base, token: "tok", urlSession: session())
      return (code, key)
    }()

    let holderCode = try await SyncLinkDriver.holderCode(
      holder, baseURL: base, token: "tok", urlSession: session())
    try await SyncLinkDriver.holderDeliver(
      holder, baseURL: base, token: "tok", syncKey: syncKey, urlSession: session())

    let (joinerCode, receivedKey) = try await joinerSide

    #expect(holderCode == joinerCode)
    #expect(holderCode.count == 6)
    #expect(receivedKey == syncKey)
  }
}
