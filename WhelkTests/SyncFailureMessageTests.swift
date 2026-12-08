import Foundation
import Testing
import WhelkKit

@testable import Whelk

struct SyncFailureMessageTests {
  @Test func anAuthFailureTellsThePersonToAddTheServerAgain() {
    let message = CrossDeviceSyncSection.syncFailureMessage(
      AdapterError.http(status: 401, serverMessage: nil), host: "gpu-box")
    #expect(message.contains("Add the server again"))
    #expect(message.contains("gpu-box"))
  }

  @Test func aForbiddenFailureAlsoTellsThePersonToAddTheServerAgain() {
    let message = CrossDeviceSyncSection.syncFailureMessage(
      AdapterError.http(status: 403, serverMessage: nil), host: "gpu-box")
    #expect(message.contains("Add the server again"))
  }

  @Test func anUnexpectedStatusNamesTheStatusAndTheHost() {
    let message = CrossDeviceSyncSection.syncFailureMessage(
      AdapterError.http(status: 503, serverMessage: nil), host: "gpu-box")
    #expect(message.contains("503"))
    #expect(message.contains("gpu-box"))
  }

  @Test func aConnectionFailureReadsAsUnreachable() {
    let message = CrossDeviceSyncSection.syncFailureMessage(
      URLError(.cannotConnectToHost), host: "gpu-box")
    #expect(message.contains("could not reach"))
  }

  @Test func anUnreachableServerReadsAsUnreachable() {
    let message = CrossDeviceSyncSection.syncFailureMessage(
      AdapterError.agentUnreachable(address: "gpu-box:41235", seconds: 30, reason: .refused),
      host: "gpu-box")
    #expect(message.contains("could not reach"))
  }

  @Test func anAnswerTheAppCannotReadNamesTheHostAndNotReach() {
    let message = CrossDeviceSyncSection.syncFailureMessage(
      AdapterError.serverAnswerUnreadable, host: "gpu-box")
    #expect(message.contains("gpu-box"))
    #expect(!message.contains("could not reach"))
  }

  private struct RecordRefused: Error, CustomStringConvertible {
    var description: String { "record refused the remote rows" }
  }

  @Test func aFailureInTheAppSaysSoAndKeepsTheDetail() {
    let message = CrossDeviceSyncSection.syncFailureMessage(RecordRefused(), host: "gpu-box")
    #expect(!message.contains("could not reach"))
    #expect(message.contains("on this device"))
    #expect(message.contains("record refused the remote rows"))
  }
}
