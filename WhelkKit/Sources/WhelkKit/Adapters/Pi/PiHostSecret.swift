import Foundation

public struct PiHostSecret: Sendable {
  private let keyStore: any SecretStore
  private let hostKeyStore: any SecretStore
  private let passphraseStore: any SecretStore

  public init(
    keyStore: any SecretStore = KeychainSecretStore(service: "app.whelk.pi-key"),
    hostKeyStore: any SecretStore = KeychainSecretStore(service: "app.whelk.pi-hostkey"),
    passphraseStore: any SecretStore = KeychainSecretStore(service: "app.whelk.pi-passphrase")
  ) {
    self.keyStore = keyStore
    self.hostKeyStore = hostKeyStore
    self.passphraseStore = passphraseStore
  }

  public func privateKeyPEM(for connection: PiConnection) throws -> String? {
    try keyStore.secret(for: connection.keychainTag)
  }

  public func setPrivateKeyPEM(_ pem: String?, for connection: PiConnection) throws {
    try keyStore.setSecret(pem, for: connection.keychainTag)
  }

  public func passphrase(for connection: PiConnection) throws -> String? {
    try passphraseStore.secret(for: connection.keychainTag)
  }

  public func setPassphrase(_ passphrase: String?, for connection: PiConnection) throws {
    try passphraseStore.setSecret(passphrase, for: connection.keychainTag)
  }

  public func hostKeyFingerprint(for connection: PiConnection) throws -> String? {
    try hostKeyStore.secret(for: connection.keychainTag)
  }

  public func setHostKeyFingerprint(_ fingerprint: String?, for connection: PiConnection) throws {
    try hostKeyStore.setSecret(fingerprint, for: connection.keychainTag)
  }
}
