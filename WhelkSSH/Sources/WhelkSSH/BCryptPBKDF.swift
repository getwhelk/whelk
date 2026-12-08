import CBCryptPBKDF
import Foundation

enum BCryptPBKDF {

  static func derive(passphrase: [UInt8], salt: [UInt8], rounds: Int, keyLength: Int) throws
    -> [UInt8]
  {
    guard rounds >= 1 else {
      throw OpenSSHPrivateKeyError.malformed(
        "the key's bcrypt KDF options are invalid (rounds < 1)")
    }
    guard !salt.isEmpty, keyLength > 0 else {
      throw OpenSSHPrivateKeyError.malformed("the key's bcrypt KDF options are invalid")
    }
    guard !passphrase.isEmpty else {
      throw OpenSSHPrivateKeyError.passphraseRequired
    }

    var key = [UInt8](repeating: 0, count: keyLength)
    let status = passphrase.withUnsafeBufferPointer { pass in
      salt.withUnsafeBufferPointer { saltBytes in
        key.withUnsafeMutableBufferPointer { out in
          pass.baseAddress!.withMemoryRebound(to: CChar.self, capacity: pass.count) { chars in
            bcrypt_pbkdf(
              chars, pass.count,
              saltBytes.baseAddress!, saltBytes.count,
              out.baseAddress!, out.count,
              UInt32(rounds))
          }
        }
      }
    }
    guard status == 0 else {
      throw OpenSSHPrivateKeyError.malformed("the key's bcrypt KDF options are invalid")
    }
    return key
  }
}
