import Testing
import WhelkKit

@testable import Whelk

@Suite("Private network key, through the core")
struct OverlayKeyCoreTests {
  @Test("a minted key is the shape the server accepts")
  func shape() throws {
    let key = try OverlayKey.generate()
    #expect(
      overlayPublicKeyIsWellformed(key: key),
      "a key this app mints and a key that server refuses cannot be different questions")
  }

  @Test("a minted key derives a public key that is not the private half")
  func derives() throws {
    let privateKey = try OverlayKey.generate()
    let publicKey = try overlayPublicKeyFor(privateKey: privateKey)
    #expect(publicKey != privateKey, "the published half is not the private half")
    #expect(overlayPublicKeyIsWellformed(key: publicKey))
  }

  @Test("two devices do not mint the same key")
  func distinct() throws {
    #expect(try OverlayKey.generate() != OverlayKey.generate())
  }
}
