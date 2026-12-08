import Testing

@testable import WhelkSSH

@Suite("bcrypt_pbkdf vectors")
struct BCryptPBKDFVectorTests {

  private func hex(_ bytes: [UInt8]) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
  }

  @Test("an ASCII passphrase derives the pinned key")
  func asciiVector() throws {
    let key = try BCryptPBKDF.derive(
      passphrase: Array("correct horse battery staple".utf8),
      salt: Array("0123456789abcdef".utf8), rounds: 16, keyLength: 48)
    #expect(
      hex(key)
        == "94848f7f274c333fc71b71f46d7ae94e916dc549be8d530cd0bc5f64760394ee342d656e10ba6041c4358409a758aeac"
    )
  }

  @Test("a non-ASCII passphrase derives the pinned key")
  func accentedVector() throws {
    let key = try BCryptPBKDF.derive(
      passphrase: Array("café ünïcode 🐚".utf8),
      salt: Array("saltsaltsaltsalt".utf8), rounds: 8, keyLength: 32)
    #expect(hex(key) == "eeea28be89c33981648e35c72ea4440ca8598a0411a29d21bea3daccd0334c04")
  }

  @Test("the smallest inputs derive the pinned key")
  func minimalVector() throws {
    let key = try BCryptPBKDF.derive(
      passphrase: Array("a".utf8), salt: Array("b".utf8), rounds: 1, keyLength: 16)
    #expect(hex(key) == "9816e8eb03eabaa71a9e89805252fc02")
  }

  @Test("the refusals stay apart, because they send somebody somewhere different")
  func refusalsAreDistinct() {
    #expect(throws: OpenSSHPrivateKeyError.passphraseRequired) {
      _ = try BCryptPBKDF.derive(passphrase: [], salt: [1], rounds: 1, keyLength: 16)
    }
    #expect(throws: (any Error).self) {
      _ = try BCryptPBKDF.derive(passphrase: [1], salt: [], rounds: 1, keyLength: 16)
    }
    #expect(throws: (any Error).self) {
      _ = try BCryptPBKDF.derive(passphrase: [1], salt: [1], rounds: 0, keyLength: 16)
    }
  }
}
