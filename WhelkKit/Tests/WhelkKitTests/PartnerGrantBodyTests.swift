import Foundation
import Testing
import WhelkCore

@testable import WhelkKit

@Suite("Partner grant request")
struct PartnerGrantBodyTests {

  private func body(_ renewable: Bool) throws -> [String: Any] {
    let call = partnerGrantCall(
      partner: "Klik", allowedModels: ["local/qwen"], ratePerMin: 0, expiresSeconds: 3600,
      renewable: renewable)
    let text = try #require(call.body)
    let object = try JSONSerialization.jsonObject(with: Data(text.utf8))
    return try #require(object as? [String: Any])
  }

  @Test("the request carries the renewable choice the person made")
  func carriesRenewable() throws {
    let on = try body(true)
    let off = try body(false)
    #expect(on["renewable"] as? Bool == true)
    #expect(off["renewable"] as? Bool == false)
    #expect(on["allowed_models"] as? [String] == ["local/qwen"])
  }

  @Test("the renewable grant list reads each grant the server lists")
  func readsTheList() {
    #expect(
      renewableGrants(
        body:
          #"{"grants":[{"id":"c1","partner":"Klik","allowed_models":["local/qwen"],"expires_at":9}]}"#
      ) == [
        SeatClient.RenewableGrant(
          id: "c1", partner: "Klik", allowedModels: ["local/qwen"], expiresAt: 9)
      ])
    #expect(renewableGrants(body: "not json").isEmpty)
  }
}

@Suite("Seat invite")
struct SeatInviteTests {

  @Test("the invite call posts an empty body to the roster")
  func postsToTheRoster() {
    let call = rosterInviteCall()
    #expect(call.method == "POST")
    #expect(call.path == "roster/invite")
    #expect(call.body == "{}")
  }

  @Test("the invite code is read from the answer")
  func readsTheCode() {
    #expect(rosterInviteCode(body: #"{"code":"abc-123","sub":null}"#) == "abc-123")
    #expect(rosterInviteCode(body: #"{"code":""}"#) == nil)
    #expect(rosterInviteCode(body: "not json") == nil)
  }

  @Test("the invite link carries the server and the code, and decodes back")
  func linkRoundTrips() throws {
    let url = try #require(URL(string: "https://mac-mini.local:41235"))
    let link = SeatClient.inviteLink(baseURL: url, code: "abc-123")
    #expect(link.hasPrefix("whelk://seat?"))
    let decoded = try #require(decodeSeatInvite(text: link))
    #expect(decoded.code == "abc-123")
    #expect(decoded.url == "https://mac-mini.local:41235")
  }
}
