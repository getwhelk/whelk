import CryptoKit
import Foundation
import WhelkCore

final class PresetSignatureVerifier: SignatureVerifier {
  func verify(message: Data, signature: Data, publicKey: Data) -> Bool {
    guard let key = try? P256.Signing.PublicKey(derRepresentation: publicKey),
      let signature = try? P256.Signing.ECDSASignature(derRepresentation: signature)
    else {
      return false
    }
    return key.isValidSignature(signature, for: message)
  }
}
