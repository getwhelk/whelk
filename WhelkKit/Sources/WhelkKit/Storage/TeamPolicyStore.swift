import Foundation
import WhelkCore

public struct TeamPolicyStore: @unchecked Sendable {
  private let defaults: UserDefaults
  private let roots: [TrustedRoot]
  private let clock: @Sendable () -> Int64
  private let key = "app.whelk.team-policy"
  private let managedKey = "app.whelk.managed-policy"

  public init(
    defaults: UserDefaults = .standard,
    roots: [TrustedRoot] = managedPolicyRoots(),
    clock: @escaping @Sendable () -> Int64 = { Int64(Date().timeIntervalSince1970) }
  ) {
    self.defaults = defaults
    self.roots = roots
    self.clock = clock
  }

  public func policyJSON() -> String? {
    defaults.string(forKey: key)
  }

  public func setPolicyJSON(_ json: String?) {
    guard let json, !json.isEmpty else {
      defaults.removeObject(forKey: key)
      return
    }
    defaults.set(json, forKey: key)
  }

  public var isManaged: Bool { policyJSON() != nil }

  public func managedEnvelope() -> String? {
    defaults.string(forKey: managedKey)
  }

  public func clearManagedEnvelope() {
    defaults.removeObject(forKey: managedKey)
  }

  @discardableResult
  public func adoptManagedAnswer(_ answer: String?) -> ManagedPolicy? {
    let next = managedPolicyAfter(
      stored: managedEnvelope(), answer: answer, now: clock(), roots: roots)
    if let next {
      defaults.set(next, forKey: managedKey)
    } else {
      defaults.removeObject(forKey: managedKey)
    }
    return managedPolicy()
  }

  public func managedPolicy() -> ManagedPolicy? {
    managedPolicyInForce(stored: managedEnvelope(), now: clock(), roots: roots)
  }

  public func effectivePolicy() -> TeamPolicy {
    effectiveTeamPolicy(
      roster: policyJSON().map { decodePolicy(json: $0) }, managed: managedPolicy(), now: clock())
  }

  public func retentionCutoffMs() -> Int64? {
    policyRetentionCutoffMs(policy: effectivePolicy(), nowMs: clock() * 1000)
  }
}
