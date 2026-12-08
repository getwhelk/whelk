import Foundation
import WhelkKit

enum SyncLinkFailure: Error {
  case crypto
  case outOfOrder
  case timedOut
}

enum SyncLinkDriver {
  static let poll: Duration = .milliseconds(400)
  static let timeout: Duration = .seconds(120)

  private static func step<T>(_ body: () throws -> T) throws -> T {
    do {
      return try body()
    } catch let fault as SyncLinkError {
      switch fault {
      case .WrongRole, .WrongStep: throw SyncLinkFailure.outOfOrder
      case .BadKey, .BadCommitment: throw SyncLinkFailure.crypto
      }
    }
  }

  final class Holder: Sendable {
    let link: SyncLink
    let id: String

    init(link: SyncLink, id: String) {
      self.link = link
      self.id = id
    }
  }

  final class Joiner: Sendable {
    let link: SyncLink
    let id: String

    init(link: SyncLink, id: String) {
      self.link = link
      self.id = id
    }
  }

  static func holderOffer(
    baseURL: URL,
    token: String?,
    urlSession: URLSession? = nil
  ) async throws -> Holder {
    guard let link = syncLinkNew(role: .holder) else { throw SyncLinkFailure.crypto }
    let id = try await SyncClient.createLink(baseURL: baseURL, token: token, urlSession: urlSession)
    return Holder(link: link, id: id)
  }

  static func holderCode(
    _ holder: Holder,
    baseURL: URL,
    token: String?,
    urlSession: URLSession? = nil
  ) async throws -> String {
    let commitment = try await waitForSlot(
      baseURL: baseURL, token: token, link: holder.id, slot: "commitment", urlSession: urlSession)
    let publicKey = try step { try holder.link.publicKey() }
    try await SyncClient.putSlot(
      baseURL: baseURL, link: holder.id, slot: "holder", data: publicKey, token: token,
      urlSession: urlSession)
    let joinerPublic = try await waitForSlot(
      baseURL: baseURL, token: token, link: holder.id, slot: "joiner", urlSession: urlSession)
    return try step {
      try holder.link.acceptJoiner(joinerPublic: joinerPublic, joinerCommitment: commitment)
    }
  }

  static func holderDeliver(
    _ holder: Holder,
    baseURL: URL,
    token: String?,
    syncKey: Data,
    urlSession: URLSession? = nil
  ) async throws {
    let wrapped = try step { try holder.link.wrap(syncKey: syncKey) }
    try await SyncClient.putSlot(
      baseURL: baseURL, link: holder.id, slot: "wrapped", data: wrapped, token: token,
      urlSession: urlSession)
  }

  static func joinerBegin(
    baseURL: URL,
    token: String?,
    id: String,
    urlSession: URLSession? = nil
  ) async throws -> Joiner {
    guard let link = syncLinkNew(role: .joiner) else { throw SyncLinkFailure.crypto }
    let commitment = try step { try link.commitment() }
    try await SyncClient.putSlot(
      baseURL: baseURL, link: id, slot: "commitment", data: commitment, token: token,
      urlSession: urlSession)
    return Joiner(link: link, id: id)
  }

  static func joinerCode(
    _ joiner: Joiner,
    baseURL: URL,
    token: String?,
    urlSession: URLSession? = nil
  ) async throws -> String {
    let holderPublic = try await waitForSlot(
      baseURL: baseURL, token: token, link: joiner.id, slot: "holder", urlSession: urlSession)
    let code = try step { try joiner.link.acceptHolder(holderPublic: holderPublic) }
    let publicKey = try step { try joiner.link.publicKey() }
    try await SyncClient.putSlot(
      baseURL: baseURL, link: joiner.id, slot: "joiner", data: publicKey, token: token,
      urlSession: urlSession)
    return code
  }

  static func joinerReceive(
    _ joiner: Joiner,
    baseURL: URL,
    token: String?,
    urlSession: URLSession? = nil
  ) async throws -> Data {
    let wrapped = try await waitForSlot(
      baseURL: baseURL, token: token, link: joiner.id, slot: "wrapped", urlSession: urlSession)
    return try step { try joiner.link.unwrap(wrapped: wrapped) }
  }

  private static func waitForSlot(
    baseURL: URL,
    token: String?,
    link: String,
    slot: String,
    urlSession: URLSession?
  ) async throws -> Data {
    let clock = ContinuousClock()
    let deadline = clock.now.advanced(by: timeout)
    while true {
      if let data = try await SyncClient.getSlot(
        baseURL: baseURL, link: link, slot: slot, token: token, urlSession: urlSession)
      {
        return data
      }
      if clock.now >= deadline { throw SyncLinkFailure.timedOut }
      try await Task.sleep(for: poll)
    }
  }
}
