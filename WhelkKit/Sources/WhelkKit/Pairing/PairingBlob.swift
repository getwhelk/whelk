import Foundation

public struct PairingBlob: Codable, Equatable, Sendable {
  public var version: Int
  public var name: String?
  public var urls: [String]
  public var token: String?
  public var kind: String?

  public init(
    version: Int = PairingBlob.currentVersion,
    name: String? = nil,
    urls: [String],
    token: String? = nil,
    kind: String? = nil
  ) {
    self.version = version
    self.name = name
    self.urls = urls
    self.token = token
    self.kind = kind
  }

  public var serverKind: Result<ServerKind, PairingError> {
    guard let kind, !kind.isEmpty else { return .success(.opencode) }
    guard let parsed = ServerKind(rawValue: kind) else {
      return .failure(.unsupportedKind(kind))
    }
    guard parsed.isPairable else { return .failure(.unsupportedKind(kind)) }
    return .success(parsed)
  }

  public static let currentVersion = 1

  public static let maxCandidates = 8

  public var resolvedURLs: [URL] {
    urls
      .compactMap { URL(userEntered: $0) }
      .filter { ["http", "https"].contains($0.scheme?.lowercased() ?? "") }
      .prefix(Self.maxCandidates)
      .map { $0 }
  }

  public static func decode(from raw: String) throws -> PairingBlob {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { throw PairingError.malformed }

    let encoded = try extractEncodedPayload(from: trimmed)
    guard let data = Data(base64url: encoded) else { throw PairingError.malformed }
    guard let blob = try? JSONDecoder().decode(PairingBlob.self, from: data) else {
      throw PairingError.malformed
    }
    guard blob.version == currentVersion else {
      throw PairingError.unsupportedVersion(blob.version)
    }
    guard !blob.resolvedURLs.isEmpty else { throw PairingError.noUsableURL }
    if case .failure(let error) = blob.serverKind { throw error }
    return blob
  }

  private static func extractEncodedPayload(from input: String) throws -> String {
    guard input.lowercased().hasPrefix("whelk://") else { return input }
    guard let components = URLComponents(string: input),
      components.host == "pair",
      let blob = components.queryItems?.first(where: { $0.name == "blob" })?.value,
      !blob.isEmpty
    else {
      throw PairingError.malformed
    }
    return blob
  }
}

public enum PairingError: Error, Equatable {
  case malformed
  case unsupportedVersion(Int)
  case noUsableURL
  case unsupportedKind(String)

  public var userMessage: String {
    switch self {
    case .malformed:
      return String(
        localized:
          "That doesn't look like a Whelk pairing code. Copy it again, or scan the QR your server shows.",
        bundle: .module,
        comment: "Shown when a pasted pairing code can't be decoded at all."
      )
    case .unsupportedVersion:
      return String(
        localized: "That pairing code is for a newer version of Whelk. Update the app to use it.",
        bundle: .module,
        comment: "Shown when a pairing code's version is newer than this build understands."
      )
    case .noUsableURL:
      return String(
        localized: "That pairing code has no usable server address. Regenerate it on your server.",
        bundle: .module,
        comment: "Shown when a pairing code decodes but carries no reachable server address."
      )
    case .unsupportedKind:
      return String(
        localized:
          "That pairing code is for a kind of server this version of Whelk doesn't run. Update the app, or pair a server it knows.",
        bundle: .module,
        comment: "Shown when a pairing code names a backend this build does not support."
      )
    }
  }
}

extension Data {
  init?(base64url string: String) {
    var s = string.replacingOccurrences(of: "-", with: "+")
      .replacingOccurrences(of: "_", with: "/")
    let remainder = s.count % 4
    if remainder > 0 {
      s.append(String(repeating: "=", count: 4 - remainder))
    }
    guard let data = Data(base64Encoded: s) else { return nil }
    self = data
  }

  var base64url: String {
    base64EncodedString()
      .replacingOccurrences(of: "+", with: "-")
      .replacingOccurrences(of: "/", with: "_")
      .replacingOccurrences(of: "=", with: "")
  }
}
