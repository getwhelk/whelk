import Foundation
import Testing

@testable import Whelk

@Suite("The wake-push registration request")
@MainActor
struct WakePushTests {
  private let token = Data([0x0a, 0x1b, 0xff])
  private let hub = URL(string: "https://server.example")!

  private func body(_ request: URLRequest) throws -> [String: String] {
    let data = try #require(request.httpBody)
    return try #require(
      try JSONSerialization.jsonObject(with: data) as? [String: String])
  }

  @Test("Enabling posts the token and the bundle id to push/register")
  func enabledRegisters() throws {
    let request = try #require(
      WakePush.registration(
        token: token, to: hub, enabled: true, bearer: "abc", bundleID: "app.whelk.Whelk"))
    #expect(request.url?.absoluteString == "https://server.example/push/register")
    #expect(request.httpMethod == "POST")
    #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer abc")
    let body = try body(request)
    #expect(body["token"] == "0a1bff")
    #expect(body["bundle_id"] == "app.whelk.Whelk")
  }

  @Test("Disabling posts the token to push/unregister and names no bundle id")
  func disabledUnregisters() throws {
    let request = try #require(
      WakePush.registration(
        token: token, to: hub, enabled: false, bearer: "abc", bundleID: "app.whelk.Whelk"))
    #expect(request.url?.absoluteString == "https://server.example/push/unregister")
    let body = try body(request)
    #expect(body["token"] == "0a1bff")
    #expect(body["bundle_id"] == nil)
  }

  @Test("A trailing slash on the server address does not double the path")
  func trimsTrailingSlash() throws {
    let request = try #require(
      WakePush.registration(
        token: token, to: URL(string: "https://server.example/")!, enabled: true, bearer: nil,
        bundleID: "app.whelk.Whelk"))
    #expect(request.url?.absoluteString == "https://server.example/push/register")
    #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
  }
}
