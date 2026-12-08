import Crypto
import Foundation
import NIOSSH

/// The fingerprint in the form `ssh-keygen -lf` prints, `SHA256:` and the
/// digest as unpadded base64, so a person can match what Whelk pinned
/// against what the server's own tooling shows. That comparison is the
/// one thing trust-on-first-use rests on.
enum SSHHostKeyFingerprint {
  static let prefix = "SHA256:"

  static func sha256(of key: NIOSSHPublicKey) -> String {
    sha256(ofOpenSSHLine: String(openSSHPublicKey: key))
  }

  static func sha256(ofOpenSSHLine line: String) -> String {
    let fields = line.split(separator: " ", maxSplits: 2, omittingEmptySubsequences: true)
    let digest: SHA256.Digest
    if fields.count >= 2, let blob = Data(base64Encoded: String(fields[1])) {
      digest = SHA256.hash(data: blob)
    } else {
      digest = SHA256.hash(data: Data(line.utf8))
    }
    return prefix + canonical(Data(digest).base64EncodedString())
  }

  /// Two spellings of one fingerprint compare equal: with or without the
  /// prefix, padded or not, so a pin written by an earlier build (padded,
  /// unprefixed) still matches the form this build prints.
  static func matches(_ a: String, _ b: String) -> Bool {
    canonical(a) == canonical(b)
  }

  static func canonical(_ text: String) -> String {
    var body = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if body.hasPrefix(prefix) { body.removeFirst(prefix.count) }
    while body.hasSuffix("=") { body.removeLast() }
    return body
  }
}

extension NIOSSHPrivateKey {
  public init(rawEd25519PrivateKey: Data) throws {
    self.init(
      ed25519Key: try Curve25519.Signing.PrivateKey(rawRepresentation: rawEd25519PrivateKey))
  }
}
