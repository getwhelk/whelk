import NIOConcurrencyHelpers
import NIOCore
import NIOSSH
import WhelkKit

/// `@unchecked Sendable` because NIOSSH drives `nextAuthenticationType` on the
/// channel's event loop; its mutable state is written there only.
final class SinglePublicKeyAuthDelegate: NIOSSHClientUserAuthenticationDelegate, @unchecked Sendable
{
  private let username: String
  private let privateKey: NIOSSHPrivateKey
  private let outcome: NIOLockedValueBox<PiTransportError?>
  private var hasOfferedKey = false

  init(
    username: String, privateKey: NIOSSHPrivateKey, outcome: NIOLockedValueBox<PiTransportError?>
  ) {
    self.username = username
    self.privateKey = privateKey
    self.outcome = outcome
  }

  func nextAuthenticationType(
    availableMethods: NIOSSHAvailableUserAuthenticationMethods,
    nextChallengePromise: EventLoopPromise<NIOSSHUserAuthenticationOffer?>
  ) {
    guard !hasOfferedKey, availableMethods.contains(.publicKey) else {
      let reason: String =
        if hasOfferedKey {
          "SSH server rejected the offered public key for user \(username)"
        } else {
          "SSH server does not accept public-key authentication for user \(username)"
        }
      outcome.withLockedValue { existing in
        if existing == nil { existing = .auth(reason) }
      }
      nextChallengePromise.succeed(nil)
      return
    }

    hasOfferedKey = true
    nextChallengePromise.succeed(
      NIOSSHUserAuthenticationOffer(
        username: username,
        serviceName: "ssh-connection",
        offer: .privateKey(.init(privateKey: privateKey))
      )
    )
  }
}

/// `@unchecked Sendable` because NIOSSH calls `validateHostKey` on the
/// channel's event loop, once per connection; the only mutable state is the
/// `outcome` box, which locks. Nothing here is touched from another thread.
final class TOFUHostKeyDelegate: NIOSSHClientServerAuthenticationDelegate, @unchecked Sendable {
  private let pinnedFingerprint: String?
  /// Persists a first-seen fingerprint and says whether it did. A pin that
  /// failed to persist is a connection that fails: trusting a key nothing
  /// will remember is what turns trust-on-first-use into trust-every-time.
  private let onPinned: (@Sendable (String) -> Bool)?
  private let outcome: NIOLockedValueBox<PiTransportError?>

  init(
    pinnedFingerprint: String?,
    onPinned: (@Sendable (String) -> Bool)?,
    outcome: NIOLockedValueBox<PiTransportError?>
  ) {
    self.pinnedFingerprint = pinnedFingerprint
    self.onPinned = onPinned
    self.outcome = outcome
  }

  func validateHostKey(hostKey: NIOSSHPublicKey, validationCompletePromise: EventLoopPromise<Void>)
  {
    let fingerprint = SSHHostKeyFingerprint.sha256(of: hostKey)

    guard let pinned = pinnedFingerprint else {
      if let onPinned, !onPinned(fingerprint) {
        outcome.withLockedValue { existing in
          if existing == nil {
            existing = .hostKeyMismatch(
              "The host key \(fingerprint) could not be remembered, so the connection was refused rather than trusted without a pin. Check the keychain, then connect again."
            )
          }
        }
        validationCompletePromise.fail(SSHTransportInternalError.hostKeyRejected)
        return
      }
      validationCompletePromise.succeed(())
      return
    }

    guard SSHHostKeyFingerprint.matches(pinned, fingerprint) else {
      outcome.withLockedValue { existing in
        if existing == nil {
          existing = .hostKeyMismatch(
            "Presented host key fingerprint \(fingerprint) does not match pinned \(pinned)"
          )
        }
      }
      validationCompletePromise.fail(SSHTransportInternalError.hostKeyRejected)
      return
    }

    validationCompletePromise.succeed(())
  }
}
