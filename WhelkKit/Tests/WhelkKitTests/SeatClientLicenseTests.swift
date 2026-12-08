import Foundation
import Testing

@testable import WhelkKit

@Suite("Seat client license read")
struct SeatClientLicenseTests {
  private func stubbedSession(host: String, responses: [StubURLProtocol.StubResponse]) -> URLSession
  {
    StubURLProtocol.register(host: host, responses: responses)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  @Test("a 404 from the license route reads as absent, not an error")
  func aMissingModuleReadsAsAbsent() async throws {
    let host = "seat-absent.local"
    let session = stubbedSession(host: host, responses: [.http(status: 404, body: Data())])
    let info = try await SeatClient.license(
      baseURL: URL(string: "http://\(host):41235")!, urlSession: session)
    #expect(info == nil)
  }

  @Test("a non-404 failure from the license route still throws")
  func aServerErrorStillThrows() async throws {
    let host = "seat-error.local"
    let session = stubbedSession(host: host, responses: [.http(status: 500, body: Data())])
    await #expect(throws: AdapterError.self) {
      _ = try await SeatClient.license(
        baseURL: URL(string: "http://\(host):41235")!, urlSession: session)
    }
  }
}
