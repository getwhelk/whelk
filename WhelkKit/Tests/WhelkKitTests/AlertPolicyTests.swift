import Foundation
import Testing

@testable import WhelkKit

@Suite("Alert policy")
struct AlertPolicyTests {
  private let r1 = PermissionRequestID("r1")
  private let r2 = PermissionRequestID("r2")

  @Test("nothing parked, nothing showing")
  func quiet() {
    #expect(AlertPolicy.decide(.init()) == .none)
  }

  @Test("a question parks while you are elsewhere")
  func parksAway() {
    #expect(AlertPolicy.decide(.init(pending: r1, isVisible: false)) == .post(r1))
  }

  @Test("a question parks while you are looking at it")
  func parksVisible() {
    #expect(AlertPolicy.decide(.init(pending: r1, isVisible: true)) == .none)
  }

  @Test("leaving the screen surfaces a question you glanced at and left")
  func leavingSurfacesIt() {
    let whileLooking = AlertPolicy.State(pending: r1, isVisible: true)
    let action = AlertPolicy.decide(whileLooking)
    #expect(action == .none)
    let alerted = AlertPolicy.alerted(after: action, from: nil)
    #expect(alerted == nil)
    #expect(AlertPolicy.decide(.init(pending: r1, alerted: alerted, isVisible: false)) == .post(r1))
  }

  @Test("answered or withdrawn takes the alert down")
  func resolved() {
    #expect(AlertPolicy.decide(.init(pending: nil, alerted: r1)) == .clear(r1))
  }

  @Test("a turn ending while a question is parked still clears it")
  func turnEnded() {
    #expect(AlertPolicy.decide(.init(pending: nil, alerted: r1, isVisible: true)) == .clear(r1))
  }

  @Test("one question replacing another in a single emission does both")
  func replaced() {
    #expect(
      AlertPolicy.decide(.init(pending: r2, alerted: r1, isVisible: false))
        == .replace(clear: r1, post: r2)
    )
  }

  @Test("a replacement while you are looking still clears the stale one")
  func replacedWhileVisible() {
    #expect(AlertPolicy.decide(.init(pending: r2, alerted: r1, isVisible: true)) == .clear(r1))
  }

  @Test("the same question already showing says nothing again")
  func alreadyShowing() {
    #expect(AlertPolicy.decide(.init(pending: r1, alerted: r1, isVisible: false)) == .none)
    #expect(AlertPolicy.decide(.init(pending: r1, alerted: r1, isVisible: true)) == .none)
  }

  @Test("what is alerted after each action")
  func alertedAfter() {
    #expect(AlertPolicy.alerted(after: .none, from: r1) == r1)
    #expect(AlertPolicy.alerted(after: .post(r1), from: nil) == r1)
    #expect(AlertPolicy.alerted(after: .clear(r1), from: r1) == nil)
    #expect(AlertPolicy.alerted(after: .replace(clear: r1, post: r2), from: r1) == r2)
  }

  @Test("a turn that parks, is answered, parks again, and ends")
  func fullTurn() {
    var alerted: PermissionRequestID?
    var actions: [AlertPolicy.Action] = []
    for pending in [r1, r1, nil, r2, nil] as [PermissionRequestID?] {
      let action = AlertPolicy.decide(.init(pending: pending, alerted: alerted, isVisible: false))
      actions.append(action)
      alerted = AlertPolicy.alerted(after: action, from: alerted)
    }
    #expect(actions == [.post(r1), .none, .clear(r1), .post(r2), .clear(r2)])
    #expect(alerted == nil)
  }

  @Test("a turn watched from the app, then left mid-question")
  func watchedThenLeft() {
    var alerted: PermissionRequestID?
    var action = AlertPolicy.decide(.init(pending: r1, alerted: alerted, isVisible: true))
    alerted = AlertPolicy.alerted(after: action, from: alerted)
    #expect(action == .none)
    action = AlertPolicy.decide(.init(pending: r1, alerted: alerted, isVisible: false))
    alerted = AlertPolicy.alerted(after: action, from: alerted)
    #expect(action == .post(r1))
    action = AlertPolicy.decide(.init(pending: nil, alerted: alerted, isVisible: false))
    #expect(action == .clear(r1))
  }

  @Test("a post made outside the loop is still cleared by it")
  func sharedBookkeeping() {
    var alerted: PermissionRequestID?

    var action = AlertPolicy.decide(.init(pending: r1, alerted: alerted, isVisible: true))
    alerted = AlertPolicy.alerted(after: action, from: alerted)
    #expect(action == .none)

    action = AlertPolicy.decide(.init(pending: r1, alerted: alerted, isVisible: false))
    alerted = AlertPolicy.alerted(after: action, from: alerted)
    #expect(action == .post(r1))

    action = AlertPolicy.decide(.init(pending: nil, alerted: alerted, isVisible: false))
    #expect(action == .clear(r1))
  }

  @Test("a re-post after a failed answer needs the record cleared first")
  func repostAfterFailure() {
    #expect(AlertPolicy.decide(.init(pending: r1, alerted: r1, isVisible: false)) == .none)
    #expect(AlertPolicy.decide(.init(pending: r1, alerted: nil, isVisible: false)) == .post(r1))
  }

  @Test("a post that failed leaves nothing recorded as alerted")
  func failedPostNotRecorded() {
    let action = AlertPolicy.decide(.init(pending: r1, isVisible: false))
    #expect(action == .post(r1))
    #expect(AlertPolicy.alerted(after: action, from: nil) == r1)
    #expect(AlertPolicy.decide(.init(pending: r1, alerted: nil, isVisible: false)) == .post(r1))
  }

  @Test("a turn that never parks says nothing at all")
  func neverParks() {
    var alerted: PermissionRequestID?
    for _ in 0..<5 {
      let action = AlertPolicy.decide(.init(pending: nil, alerted: alerted, isVisible: false))
      #expect(action == .none)
      alerted = AlertPolicy.alerted(after: action, from: alerted)
    }
  }
}
