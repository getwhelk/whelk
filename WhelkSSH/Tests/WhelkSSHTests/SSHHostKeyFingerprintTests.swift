import Crypto
import Foundation
import NIOSSH
import Testing

@testable import WhelkSSH

@Suite struct SSHHostKeyFingerprintTests {
  @Test func formatsAKnownOpenSSHLine() {
    let line = "ssh-ed25519 AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
    // The form `ssh-keygen -lf` prints: the prefix, and the digest unpadded.
    let expected = "SHA256:Yw3NKWbEM2aRElRIu7JbT/QSpJxzLbLIq8G4WBvXEN0"

    #expect(SSHHostKeyFingerprint.sha256(ofOpenSSHLine: line) == expected)
  }

  @Test func aPinWrittenByAnEarlierBuildStillMatches() {
    // Earlier builds pinned the padded digest with no prefix.
    let old = "Yw3NKWbEM2aRElRIu7JbT/QSpJxzLbLIq8G4WBvXEN0="
    let new = "SHA256:Yw3NKWbEM2aRElRIu7JbT/QSpJxzLbLIq8G4WBvXEN0"
    #expect(SSHHostKeyFingerprint.matches(old, new))
    #expect(SSHHostKeyFingerprint.matches(new, new))
    #expect(
      !SSHHostKeyFingerprint.matches(new, "SHA256:AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"))
  }

  @Test func ignoresATrailingComment() {
    let withComment = "ssh-ed25519 AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8= user@host"
    let withoutComment = "ssh-ed25519 AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="

    #expect(
      SSHHostKeyFingerprint.sha256(ofOpenSSHLine: withComment)
        == SSHHostKeyFingerprint.sha256(ofOpenSSHLine: withoutComment)
    )
  }

  @Test func differsForDifferentKeys() {
    let a = "ssh-ed25519 AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
    let b = "ssh-ed25519 AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="

    #expect(
      SSHHostKeyFingerprint.sha256(ofOpenSSHLine: a)
        != SSHHostKeyFingerprint.sha256(ofOpenSSHLine: b))
  }

  @Test func agreesWithThePublicKeyOverload() throws {
    let seed = Data((0..<32).map { UInt8($0) })
    let privateKey = try NIOSSHPrivateKey(rawEd25519PrivateKey: seed)
    let publicKey = privateKey.publicKey

    let viaPublicKey = SSHHostKeyFingerprint.sha256(of: publicKey)
    let viaLine = SSHHostKeyFingerprint.sha256(ofOpenSSHLine: String(openSSHPublicKey: publicKey))

    #expect(viaPublicKey == viaLine)
  }
}

@Suite struct NIOSSHPrivateKeyRawEd25519Tests {
  @Test func producesAUsableKeyFromRawBytes() throws {
    let seed = Data((0..<32).map { UInt8($0) })

    let key = try NIOSSHPrivateKey(rawEd25519PrivateKey: seed)

    let payload = Data("whelk-ssh".utf8)
    let signature = try Curve25519.Signing.PrivateKey(rawRepresentation: seed).signature(
      for: payload)
    let publicKey = try Curve25519.Signing.PrivateKey(rawRepresentation: seed).publicKey
    #expect(publicKey.isValidSignature(signature, for: payload))
    #expect(String(openSSHPublicKey: key.publicKey).hasPrefix("ssh-ed25519 "))
  }

  @Test func rejectsAWrongSizedSeed() {
    let tooShort = Data(repeating: 0, count: 16)
    #expect(throws: (any Error).self) {
      _ = try NIOSSHPrivateKey(rawEd25519PrivateKey: tooShort)
    }
  }
}
