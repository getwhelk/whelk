import Crypto
import CryptoExtras
import Foundation
import NIOSSH

public enum OpenSSHPrivateKey {
  public static func parseEd25519Seed(pem: String) throws -> Data {
    try parse(pem: pem).seed
  }

  public static func parsePrivateKey(pem: String, passphrase: String?) throws -> NIOSSHPrivateKey {
    let container = try parseContainer(pem: pem)

    let plaintext: Data
    if container.cipherName == "none" {
      plaintext = container.privateSection
    } else {
      guard let passphrase, !passphrase.isEmpty else {
        throw OpenSSHPrivateKeyError.passphraseRequired
      }
      plaintext = try decrypt(container: container, passphrase: passphrase)
    }

    return try buildPrivateKey(fromDecryptedPrivateSection: plaintext)
  }

  struct Parsed {
    let seed: Data
    let publicKey: Data
  }

  static func parse(pem: String) throws -> Parsed {
    let container = try parseContainer(pem: pem)
    guard container.cipherName == "none" else {
      throw OpenSSHPrivateKeyError.passphraseProtected
    }

    var privateReader = ByteReader(container.privateSection)
    let check1 = try privateReader.readUInt32()
    let check2 = try privateReader.readUInt32()
    guard check1 == check2 else {
      throw OpenSSHPrivateKeyError.malformed(
        "the key's integrity check failed, so the file may be corrupt")
    }

    let keyType = try privateReader.readString()
    guard keyType == "ssh-ed25519" else {
      throw OpenSSHPrivateKeyError.unsupportedKeyType(keyType)
    }
    let publicKeyBytes = try privateReader.readStringBytes()
    guard publicKeyBytes.count == 32 else {
      throw OpenSSHPrivateKeyError.malformed(
        "expected a 32-byte ed25519 public key, found \(publicKeyBytes.count)"
      )
    }
    let privateKeyBytes = try privateReader.readStringBytes()
    guard privateKeyBytes.count == 64 else {
      throw OpenSSHPrivateKeyError.malformed(
        "expected a 64-byte ed25519 private key, found \(privateKeyBytes.count)"
      )
    }

    return Parsed(seed: Data(privateKeyBytes.prefix(32)), publicKey: Data(publicKeyBytes))
  }

  private struct Container {
    let cipherName: String
    let kdfName: String
    let kdfOptions: Data
    let privateSection: Data
  }

  private static func parseContainer(pem: String) throws -> Container {
    let body = try base64Body(of: pem)
    guard let blob = Data(base64Encoded: body) else {
      throw OpenSSHPrivateKeyError.malformed("the base64 body couldn't be decoded")
    }

    var reader = ByteReader(blob)
    let magic = try reader.readBytes(15)
    guard magic.elementsEqual(Array("openssh-key-v1\0".utf8)) else {
      throw OpenSSHPrivateKeyError.malformed("missing the OpenSSH private key header")
    }

    let cipherName = try reader.readString()
    let kdfName = try reader.readString()
    let kdfOptions = try reader.readStringBytes()
    let keyCount = try reader.readUInt32()
    guard keyCount == 1 else {
      throw OpenSSHPrivateKeyError.malformed(
        "expected exactly one key in the file, found \(keyCount)")
    }
    _ = try reader.readStringBytes()

    let privateSection = try reader.readStringBytes()
    return Container(
      cipherName: cipherName, kdfName: kdfName, kdfOptions: kdfOptions,
      privateSection: privateSection)
  }

  private static func decrypt(container: Container, passphrase: String) throws -> Data {
    guard container.kdfName == "bcrypt" else {
      throw OpenSSHPrivateKeyError.malformed(
        "this key uses the \"\(container.kdfName)\" key derivation function, which isn't supported (only bcrypt is)"
      )
    }

    var kdfReader = ByteReader(container.kdfOptions)
    let salt = try kdfReader.readStringBytes()
    let rounds = try kdfReader.readUInt32()

    let keyLength: Int
    let ivLength: Int
    switch container.cipherName {
    case "aes256-ctr", "aes256-gcm@openssh.com":
      keyLength = 32
      ivLength = container.cipherName == "aes256-ctr" ? 16 : 12
    default:
      throw OpenSSHPrivateKeyError.malformed(
        "this key is encrypted with \"\(container.cipherName)\", which isn't supported "
          + "(only aes256-ctr and aes256-gcm@openssh.com are)"
      )
    }

    // The vendored bcrypt wipes its own buffers; on the Swift side the
    // passphrase bytes and the derived key/IV are overwritten before they go
    // out of scope. Swift's `String` and `SymmetricKey` keep copies this
    // cannot reach, which is the limit of what a wipe here can do.
    var passphraseBytes = Array(passphrase.utf8)
    var keyIV = try BCryptPBKDF.derive(
      passphrase: passphraseBytes,
      salt: Array(salt),
      rounds: Int(rounds),
      keyLength: keyLength + ivLength
    )
    SecretBytes.wipe(&passphraseBytes)
    defer { SecretBytes.wipe(&keyIV) }
    let symmetricKey = SymmetricKey(data: keyIV.prefix(keyLength))
    let iv = Array(keyIV.suffix(ivLength))

    let plaintext: Data
    switch container.cipherName {
    case "aes256-ctr":
      let nonce = try AES._CTR.Nonce(nonceBytes: iv)
      plaintext = try AES._CTR.decrypt(container.privateSection, using: symmetricKey, nonce: nonce)
    case "aes256-gcm@openssh.com":
      guard container.privateSection.count >= 16 else {
        throw OpenSSHPrivateKeyError.malformed(
          "the encrypted key data is too short to hold a GCM tag")
      }
      let tagStart = container.privateSection.index(
        container.privateSection.endIndex, offsetBy: -16)
      let ciphertext = container.privateSection[..<tagStart]
      let tag = container.privateSection[tagStart...]
      do {
        let sealedBox = try AES.GCM.SealedBox(
          nonce: AES.GCM.Nonce(data: iv),
          ciphertext: ciphertext,
          tag: tag
        )
        plaintext = try AES.GCM.open(sealedBox, using: symmetricKey)
      } catch {
        throw OpenSSHPrivateKeyError.incorrectPassphrase
      }
    default:
      preconditionFailure("cipherName was validated above")
    }

    if container.cipherName == "aes256-ctr" {
      var checkReader = ByteReader(plaintext)
      guard let check1 = try? checkReader.readUInt32(), let check2 = try? checkReader.readUInt32(),
        check1 == check2
      else {
        throw OpenSSHPrivateKeyError.incorrectPassphrase
      }
    }

    return plaintext
  }

  private static func buildPrivateKey(fromDecryptedPrivateSection data: Data) throws
    -> NIOSSHPrivateKey
  {
    var reader = ByteReader(data)
    let check1 = try reader.readUInt32()
    let check2 = try reader.readUInt32()
    guard check1 == check2 else {
      throw OpenSSHPrivateKeyError.incorrectPassphrase
    }

    let keyType = try reader.readString()
    switch keyType {
    case "ssh-ed25519":
      let publicKeyBytes = try reader.readStringBytes()
      guard publicKeyBytes.count == 32 else {
        throw OpenSSHPrivateKeyError.malformed(
          "expected a 32-byte ed25519 public key, found \(publicKeyBytes.count)"
        )
      }
      let privateKeyBytes = try reader.readStringBytes()
      guard privateKeyBytes.count == 64 else {
        throw OpenSSHPrivateKeyError.malformed(
          "expected a 64-byte ed25519 private key, found \(privateKeyBytes.count)"
        )
      }
      let seed = Data(privateKeyBytes.prefix(32))
      return NIOSSHPrivateKey(
        ed25519Key: try Curve25519.Signing.PrivateKey(rawRepresentation: seed))

    case "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521":
      _ = try reader.readString()
      _ = try reader.readStringBytes()
      let scalar = try reader.readStringBytes()

      switch keyType {
      case "ecdsa-sha2-nistp256":
        let d = try fixedWidthUnsignedInteger(fromMPInt: scalar, width: 32)
        return NIOSSHPrivateKey(p256Key: try P256.Signing.PrivateKey(rawRepresentation: d))
      case "ecdsa-sha2-nistp384":
        let d = try fixedWidthUnsignedInteger(fromMPInt: scalar, width: 48)
        return NIOSSHPrivateKey(p384Key: try P384.Signing.PrivateKey(rawRepresentation: d))
      default:
        let d = try fixedWidthUnsignedInteger(fromMPInt: scalar, width: 66)
        return NIOSSHPrivateKey(p521Key: try P521.Signing.PrivateKey(rawRepresentation: d))
      }

    default:
      throw OpenSSHPrivateKeyError.unsupportedKeyType(keyType)
    }
  }

  private static func fixedWidthUnsignedInteger(fromMPInt bytes: Data, width: Int) throws -> Data {
    var trimmed = bytes
    while trimmed.first == 0, trimmed.count > width {
      trimmed.removeFirst()
    }
    guard trimmed.count <= width else {
      throw OpenSSHPrivateKeyError.malformed(
        "the EC private key scalar is larger than its curve allows")
    }
    return Data(repeating: 0, count: width - trimmed.count) + trimmed
  }

  private static func base64Body(of pem: String) throws -> String {
    let begin = "-----BEGIN OPENSSH PRIVATE KEY-----"
    let end = "-----END OPENSSH PRIVATE KEY-----"
    guard let beginRange = pem.range(of: begin), let endRange = pem.range(of: end),
      beginRange.upperBound <= endRange.lowerBound
    else {
      throw OpenSSHPrivateKeyError.malformed(
        "not an OpenSSH private key (missing BEGIN/END markers)")
    }
    return String(pem[beginRange.upperBound..<endRange.lowerBound])
      .components(separatedBy: .whitespacesAndNewlines)
      .joined()
  }
}

private struct ByteReader {
  private let bytes: [UInt8]
  private var offset = 0

  init(_ data: Data) { self.bytes = Array(data) }

  mutating func readBytes(_ count: Int) throws -> [UInt8] {
    guard count >= 0, offset + count <= bytes.count else {
      throw OpenSSHPrivateKeyError.malformed("unexpected end of key data")
    }
    defer { offset += count }
    return Array(bytes[offset..<offset + count])
  }

  mutating func readUInt32() throws -> UInt32 {
    try readBytes(4).reduce(0) { ($0 << 8) | UInt32($1) }
  }

  mutating func readStringBytes() throws -> Data {
    let length = try readUInt32()
    return Data(try readBytes(Int(length)))
  }

  mutating func readString() throws -> String {
    guard let string = String(data: try readStringBytes(), encoding: .utf8) else {
      throw OpenSSHPrivateKeyError.malformed("expected UTF-8 text in the key data")
    }
    return string
  }
}

public enum OpenSSHPrivateKeyError: Error, Sendable, Equatable {
  case passphraseProtected
  case passphraseRequired
  case incorrectPassphrase
  case unsupportedKeyType(String)
  case malformed(String)

  public var userMessage: String {
    switch self {
    case .passphraseProtected:
      String(
        localized:
          "This SSH key is passphrase-protected. Load it where Whelk asks for its passphrase.",
        bundle: .module,
        comment: "Shown when an encrypted key is supplied on a path that can't take one."
      )
    case .passphraseRequired:
      String(
        localized: "This SSH key is passphrase-protected. Enter its passphrase to use it.",
        bundle: .module,
        comment: "Shown to prompt for the passphrase of an encrypted SSH key."
      )
    case .incorrectPassphrase:
      String(
        localized: "That passphrase didn't unlock this SSH key. Check it and try again.",
        bundle: .module,
        comment: "Shown when the supplied passphrase fails to decrypt the key."
      )
    case .unsupportedKeyType(let type):
      String(
        localized:
          "Whelk supports ed25519 and ECDSA (P256/P384/P521) SSH keys only (found \(type)).",
        bundle: .module,
        comment:
          "Shown for an SSH key whose type Whelk can't use. The placeholder is the key type found."
      )
    case .malformed(let detail):
      String(
        localized: "Couldn't read this SSH private key: \(detail).",
        bundle: .module,
        comment:
          "Shown when an SSH private key file can't be parsed. The placeholder is the parse detail."
      )
    }
  }
}

/// Overwrites a byte array in place with a call the optimizer will not drop.
enum SecretBytes {
  static func wipe(_ bytes: inout [UInt8]) {
    bytes.withUnsafeMutableBytes { raw in
      guard let base = raw.baseAddress, raw.count > 0 else { return }
      _ = memset_s(base, raw.count, 0, raw.count)
    }
  }
}
