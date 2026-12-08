import Crypto
import Foundation
import NIOSSH
import Testing

@testable import WhelkSSH

@Suite struct OpenSSHPrivateKeyTests {
  @Test func parsesARealKeyGeneratedBySSHKeygen() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ed25519")
    try Self.runSSHKeygen(sshKeygen, keyType: "ed25519", keyPath: keyPath, passphrase: "")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    let parsed = try OpenSSHPrivateKey.parse(pem: pem)

    #expect(parsed.seed.count == 32)
    #expect(parsed.publicKey.count == 32)

    let derivedPublicKey = try Curve25519.Signing.PrivateKey(rawRepresentation: parsed.seed)
      .publicKey
    #expect(Data(derivedPublicKey.rawRepresentation) == parsed.publicKey)

    let publicKeyFromFile = try Self.publicKeyBytes(
      fromOpenSSHPublicKeyFile: keyPath.appendingPathExtension("pub")
    )
    #expect(publicKeyFromFile == parsed.publicKey)
  }

  @Test func rejectsAPassphraseProtectedKey() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ed25519")
    try Self.runSSHKeygen(
      sshKeygen, keyType: "ed25519", keyPath: keyPath, passphrase: "correct-horse-battery-staple")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    #expect(throws: OpenSSHPrivateKeyError.passphraseProtected) {
      _ = try OpenSSHPrivateKey.parseEd25519Seed(pem: pem)
    }
  }

  @Test func rejectsGarbageInput() {
    #expect(throws: (any Error).self) {
      _ = try OpenSSHPrivateKey.parseEd25519Seed(pem: "not a key at all")
    }
  }

  @Test func parsePrivateKeyParsesAnUnencryptedEd25519Key() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ed25519")
    try Self.runSSHKeygen(sshKeygen, keyType: "ed25519", keyPath: keyPath, passphrase: "")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    let privateKey = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: nil)

    let expectedPublicKey = try Self.publicKey(
      fromOpenSSHPublicKeyFile: keyPath.appendingPathExtension("pub"))
    #expect(privateKey.publicKey == expectedPublicKey)
  }

  @Test func parsePrivateKeyParsesAPassphraseProtectedEd25519Key() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ed25519")
    try Self.runSSHKeygen(sshKeygen, keyType: "ed25519", keyPath: keyPath, passphrase: "hunter2")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    let privateKey = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: "hunter2")

    let expectedPublicKey = try Self.publicKey(
      fromOpenSSHPublicKeyFile: keyPath.appendingPathExtension("pub"))
    #expect(privateKey.publicKey == expectedPublicKey)
  }

  @Test func parsePrivateKeyRejectsTheWrongPassphrase() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ed25519")
    try Self.runSSHKeygen(sshKeygen, keyType: "ed25519", keyPath: keyPath, passphrase: "hunter2")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    #expect(throws: OpenSSHPrivateKeyError.incorrectPassphrase) {
      _ = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: "wrong-passphrase")
    }
  }

  @Test func parsePrivateKeyRequiresAPassphraseForAnEncryptedKey() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ed25519")
    try Self.runSSHKeygen(sshKeygen, keyType: "ed25519", keyPath: keyPath, passphrase: "hunter2")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    #expect(throws: OpenSSHPrivateKeyError.passphraseRequired) {
      _ = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: nil)
    }
    #expect(throws: OpenSSHPrivateKeyError.passphraseRequired) {
      _ = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: "")
    }
  }

  @Test func parsePrivateKeyParsesAnECDSAKey() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_ecdsa")
    try Self.runSSHKeygen(
      sshKeygen, keyType: "ecdsa", bits: "256", keyPath: keyPath, passphrase: "")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    let privateKey = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: nil)

    let expectedPublicKey = try Self.publicKey(
      fromOpenSSHPublicKeyFile: keyPath.appendingPathExtension("pub"))
    #expect(privateKey.publicKey == expectedPublicKey)
  }

  @Test func parsePrivateKeyRejectsRSA() throws {
    guard let sshKeygen = Self.sshKeygenPath else { return }

    let dir = try Self.makeTempDir()
    defer { try? FileManager.default.removeItem(at: dir) }
    let keyPath = dir.appendingPathComponent("id_rsa")
    try Self.runSSHKeygen(sshKeygen, keyType: "rsa", keyPath: keyPath, passphrase: "")

    let pem = try String(contentsOf: keyPath, encoding: .utf8)
    #expect(throws: OpenSSHPrivateKeyError.unsupportedKeyType("ssh-rsa")) {
      _ = try OpenSSHPrivateKey.parsePrivateKey(pem: pem, passphrase: nil)
    }
  }

  private static var sshKeygenPath: String? {
    for candidate in [
      "/usr/bin/ssh-keygen", "/opt/homebrew/bin/ssh-keygen", "/usr/local/bin/ssh-keygen",
    ] {
      if FileManager.default.isExecutableFile(atPath: candidate) { return candidate }
    }
    return nil
  }

  private static func makeTempDir() throws -> URL {
    let dir = FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-ssh-tests-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  private static func runSSHKeygen(
    _ sshKeygen: String,
    keyType: String,
    bits: String? = nil,
    keyPath: URL,
    passphrase: String
  ) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: sshKeygen)
    var arguments = ["-t", keyType]
    if let bits {
      arguments += ["-b", bits]
    }
    arguments += ["-N", passphrase, "-f", keyPath.path, "-C", "whelk-ssh-tests"]
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else {
      let output =
        String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
      Issue.record("ssh-keygen exited with status \(process.terminationStatus): \(output)")
      throw CocoaError(.fileWriteUnknown)
    }
  }

  private static func publicKey(fromOpenSSHPublicKeyFile url: URL) throws -> NIOSSHPublicKey {
    let line = try String(contentsOf: url, encoding: .utf8).trimmingCharacters(
      in: .whitespacesAndNewlines)
    return try NIOSSHPublicKey(openSSHPublicKey: line)
  }

  private static func publicKeyBytes(fromOpenSSHPublicKeyFile url: URL) throws -> Data {
    let line = try String(contentsOf: url, encoding: .utf8).trimmingCharacters(
      in: .whitespacesAndNewlines)
    let fields = line.split(separator: " ")
    let blob = try #require(Data(base64Encoded: String(fields[1])))
    let keyTypeLength = Int(blob.prefix(4).reduce(0) { ($0 << 8) | UInt32($1) })
    let publicKeyStart = 4 + keyTypeLength + 4
    return blob[publicKeyStart..<(publicKeyStart + 32)]
  }
}
