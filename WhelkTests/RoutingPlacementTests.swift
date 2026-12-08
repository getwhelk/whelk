import Foundation
import Testing
import WhelkKit

@testable import Whelk

struct RoutingPlacementTests {
  private func candidate(_ id: String, _ model: String, onDevice: Bool = false) -> RoutingCandidate
  {
    RoutingCandidate(serverId: id, model: model, onDevice: onDevice)
  }

  @Test func anAvailableRowRunsWithoutFallingBack() throws {
    let placement = placeTurn(
      candidate: candidate("device", "apple-on-device", onDevice: true),
      availability: .available,
      fallback: candidate("mac", "big"),
      stayOnDevice: false
    )
    guard case .run(let chosen, let movedBecause) = placement else {
      Issue.record("expected a run, got \(placement)")
      return
    }
    #expect(chosen.serverId == "device")
    #expect(movedBecause == nil)
  }

  @Test func aTurnTooLongForTheDeviceMovesToTheServer() throws {
    let placement = placeTurn(
      candidate: candidate("device", "apple-on-device", onDevice: true),
      availability: .tooLongForThisTurn,
      fallback: candidate("mac", "big"),
      stayOnDevice: false
    )
    guard case .run(let chosen, let movedBecause) = placement else {
      Issue.record("expected a run, got \(placement)")
      return
    }
    #expect(chosen.serverId == "mac")
    #expect(movedBecause == .onDeviceTooLong)
  }

  @Test func aMovedTurnGetsItsOwnSentenceRatherThanTheRefusalCopy() {
    let moved = AppEnvironment.movedNotice(server: "Mac Studio", reason: .onDeviceTooLong)
    #expect(moved.contains("Mac Studio"), "the server that answered is the detail to keep")
    #expect(!moved.contains("Pick a server"), "Whelk already picked one")
    #expect(!moved.contains("wasn't reachable"))
  }

  @Test func eachReasonForMovingReadsDifferently() {
    let sentences = [
      RoutingRefusal.onDeviceTooLong,
      .onDeviceNotDownloaded,
      .onDeviceUnsupported,
    ].map { AppEnvironment.movedNotice(server: "Mac Studio", reason: $0) }
    #expect(Set(sentences).count == sentences.count, "two reasons share a sentence")
    for sentence in sentences {
      #expect(sentence.hasPrefix("Answered by Mac Studio."))
      #expect(!sentence.contains("\u{2014}"))
    }
  }

  @Test func withNothingToFallBackOnTheReasonSurvives() throws {
    let placement = placeTurn(
      candidate: candidate("device", "apple-on-device", onDevice: true),
      availability: .notDownloaded,
      fallback: nil,
      stayOnDevice: false
    )
    guard case .refuse(let reason) = placement else {
      Issue.record("expected a refusal, got \(placement)")
      return
    }
    #expect(reason == .onDeviceNotDownloaded)
    #expect(reason.errorReason == .onDeviceNotDownloaded)
  }

  @Test func stayingOnTheDeviceRefusesRatherThanFallingBack() {
    let placement = placeTurn(
      candidate: candidate("device", "apple-on-device", onDevice: true),
      availability: .tooLongForThisTurn,
      fallback: candidate("mac", "big"),
      stayOnDevice: true
    )
    guard case .refuse(let reason) = placement else {
      Issue.record("a fallback was taken with the promise on: \(placement)")
      return
    }
    #expect(reason == .onDeviceTooLong, "and it says why, rather than blaming the device")
  }

  @Test func aNetworkRowIsRefusedWhileTheDevicePromiseHolds() {
    let placement = placeTurn(
      candidate: candidate("mac", "big"),
      availability: .available,
      fallback: nil,
      stayOnDevice: true
    )
    guard case .refuse = placement else {
      Issue.record("an available network row ran with the promise on: \(placement)")
      return
    }
  }

  @Test func thePreferenceReadsEverySpellingAndroidWrites() {
    #expect(RoutingPreference.stored("always_on_device") == .alwaysOnDevice)
    #expect(RoutingPreference.stored("ALWAYS_ON_DEVICE") == .alwaysOnDevice)
    #expect(RoutingPreference.alwaysOnDevice.rawValue == "always_on_device")
    #expect(RoutingPreference.stored("always_server") == .automatic)
    #expect(RoutingPreference.stored(nil) == .automatic, "the default is never the promise")
    #expect(RoutingPreference.stored("nonsense") == .automatic)
  }

  @MainActor
  @Test(.serialized)
  func placeRefusesANetworkRowWhileTheDevicePromiseHolds() async throws {
    let key = SettingsKeys.routingPreference
    let before = UserDefaults.standard.string(forKey: key)
    defer {
      if let before {
        UserDefaults.standard.set(before, forKey: key)
      } else {
        UserDefaults.standard.removeObject(forKey: key)
      }
    }

    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let row = ServerConfig(
      name: "Mac Studio",
      baseURL: URL(string: "http://mac.local:1234")!,
      defaultModel: "big"
    )
    let request = ChatRequest(model: "big", messages: [ChatMessage(role: .user, content: "hi")])

    UserDefaults.standard.set(RoutingPreference.automatic.rawValue, forKey: key)
    guard case .run = try environment.place(request, on: row) else {
      Issue.record("a network row must run when nothing forbids it")
      return
    }

    UserDefaults.standard.set(RoutingPreference.alwaysOnDevice.rawValue, forKey: key)
    guard case .refuse = try environment.place(request, on: row) else {
      Issue.record("the promise let a turn reach a server")
      return
    }
  }

  @Test func aRefusalRendersFromItsReasonRatherThanFromStoredCopy() {
    let error = SessionError.unroutable(.onDeviceTooLong)
    #expect(error.messageKey == .onDeviceTooLong)
    #expect(error.displayMessage == SessionError.sentence(for: .onDeviceTooLong))
    #expect(!error.displayMessage.isEmpty)
  }

  @Test func everyRoutingRefusalHasAStoredReason() {
    let pairs: [(RoutingRefusal, ErrorReason)] = [
      (.noServer, .noServer),
      (.onDeviceUnsupported, .onDeviceUnavailable),
      (.onDeviceNotDownloaded, .onDeviceNotDownloaded),
      (.onDeviceTooLong, .onDeviceTooLong),
    ]
    for (refusal, reason) in pairs {
      #expect(refusal.errorReason == reason)
      #expect(!SessionError.sentence(for: reason).isEmpty)
    }
  }
}
