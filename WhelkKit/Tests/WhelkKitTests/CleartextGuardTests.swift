import Foundation
import Testing

@testable import WhelkKit

@Suite("Cleartext guard")
struct CleartextGuardTests {

  private func send(_ url: String) throws {
    try WhelkURLSession.refuseUnsafeTransport(URLRequest(url: URL(string: url)!))
  }

  @Test("a public host over plain HTTP is refused before anything is sent")
  func publicHostRefused() {
    #expect(throws: AdapterError.cleartextToPublicHost) {
      try send("http://api.example.com/v1/models")
    }
  }

  @Test("a host written as a number is refused before anything is sent")
  func numericHostRefused() {
    #expect(throws: AdapterError.ambiguousHostLiteral) {
      try send("http://16843009/v1/models")
    }
  }

  @Test("HTTPS to a public host is allowed")
  func encryptedAllowed() throws {
    try send("https://api.anthropic.com/v1/models")
  }

  @Test(
    "a LAN address over plain HTTP is allowed",
    arguments: [
      "http://192.168.1.50:1234/v1/models",
      "http://mac-studio.local:1234/v1/models",
      "http://127.0.0.1:1234/v1/models",
    ])
  func lanAllowed(_ url: String) throws {
    try send(url)
  }

  @Test("the refusal names the fix rather than the transport failure")
  func refusalCopyIsActionable() {
    #expect(
      SessionError.sentence(for: .cleartextToPublicHost, arguments: [:])?.contains("HTTPS") == true)
    #expect(
      SessionError.sentence(for: .ambiguousHostLiteral, arguments: [:])?.contains("192.168.1.50")
        == true)
  }

  private static let productionSources: [(name: String, text: String)] = {
    let repository = URL(filePath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
    let roots = [
      repository.appending(path: "WhelkKit/Sources/WhelkKit").path,
      repository.appending(path: "Whelk").path,
    ]
    return roots.flatMap { root -> [(String, String)] in
      guard let walker = FileManager.default.enumerator(atPath: root) else { return [] }
      return walker.compactMap { entry in
        guard let path = entry as? String, path.hasSuffix(".swift") else { return nil }
        guard let text = try? String(contentsOfFile: "\(root)/\(path)", encoding: .utf8) else {
          return nil
        }
        return ((path as NSString).lastPathComponent, text)
      }
    }
  }()

  @Test("no production sender holds a raw URLSession")
  func noRawSessionProperties() {
    #expect(!Self.productionSources.isEmpty, "expected to find production sources to scan")
    let offenders = Self.productionSources
      .filter { $0.name != "WhelkURLSession.swift" }
      .filter { Self.declaresRawSessionProperty($0.text) && Self.sends($0.text) }
      .map(\.name)
    #expect(
      offenders.isEmpty,
      """
      these hold a raw URLSession and send on one, so they can send without \
      the cleartext guard; store a WhelkURLSession instead: \
      \(offenders.joined(separator: ", "))
      """
    )
  }

  @Test("no production file sends on the shared URLSession directly")
  func noDirectSharedSessionSends() {
    let offenders = Self.productionSources
      .filter { $0.name != "WhelkURLSession.swift" }
      .filter { Self.sendsOnSharedSession($0.text) }
      .map(\.name)
    #expect(
      offenders.isEmpty,
      """
      these send on URLSession.shared directly, skipping the cleartext \
      guard; wrap it in WhelkURLSession: \(offenders.joined(separator: ", "))
      """
    )
  }

  private static let sessionFactories: [String: String] = [
    "WhelkURLSession.swift": "the wrapper itself",
    "OpenAICompatAdapter.swift":
      "builds the shared streaming session, whose timeouts every adapter takes",
    "AgentRouteProber.swift":
      "builds a short-timeout ephemeral session for pairing probes, and wraps it on the next line",
  ]

  @Test("a raw URLSession can only be obtained where it is accounted for")
  func rawSessionAcquisitionIsAccountedFor() {
    let offenders = Self.productionSources
      .filter { Self.sessionFactories[$0.name] == nil }
      .filter { Self.acquiresRawSession($0.text) }
      .map(\.name)
    #expect(
      offenders.isEmpty,
      """
      these obtain a raw URLSession, which is how a send escapes the \
      guard without naming it: \(offenders.joined(separator: ", ")). \
      Take a WhelkURLSession, or add the file here with its reason.
      """
    )
  }

  @Test("no production sender takes a raw URLSession as a parameter")
  func noRawSessionParameters() {
    let offenders = Self.productionSources
      .filter { $0.name != "WhelkURLSession.swift" }
      .filter { Self.takesRawSessionParameter($0.text) && Self.sends($0.text) }
      .map(\.name)
    #expect(
      offenders.isEmpty,
      """
      these take a raw URLSession as a parameter and send on it, so the \
      request never meets the cleartext guard: \(offenders.joined(separator: ", ")). \
      Take `URLSession? = nil` and wrap it in WhelkURLSession.
      """
    )
  }

  @Test("no production file uses an unwrapped URLSession overload")
  func noUnwrappedOverloads() {
    let offenders = Self.productionSources
      .filter { $0.name != "WhelkURLSession.swift" }
      .filter { source in Self.unwrappedOverloads.contains { source.text.contains($0) } }
      .map(\.name)
    #expect(
      offenders.isEmpty,
      """
      these use a URLSession overload WhelkURLSession does not wrap, so \
      the request never meets the guard: \(offenders.joined(separator: ", ")). \
      Add the overload to WhelkURLSession rather than calling it directly.
      """
    )
  }

  @Test("the structural checks recognize the offending spellings")
  func checksCatchTheirOwnBug() {
    #expect(Self.declaresRawSessionProperty("    private let urlSession: URLSession\n"))
    #expect(Self.declaresRawSessionProperty("var session: URLSession = .shared\n"))
    #expect(!Self.declaresRawSessionProperty("    var urlSession: WhelkURLSession\n"))
    #expect(!Self.declaresRawSessionProperty("        urlSession: URLSession? = nil\n"))
    #expect(!Self.declaresRawSessionProperty("        let bytes: URLSession.AsyncBytes\n"))

    #expect(Self.sends("try await urlSession.data(for: request)"))
    #expect(Self.sends("try await urlSession.bytes(for: request, delegate: d)"))
    #expect(!Self.sends("let request = URLRequest(url: url)"))

    #expect(Self.sendsOnSharedSession("try await URLSession.shared.data(for: request)"))
    #expect(Self.sendsOnSharedSession("try await URLSession.shared.bytes(for: request)"))
    #expect(!Self.sendsOnSharedSession("try await WhelkURLSession(.shared).data(for: request)"))

    #expect(Self.acquiresRawSession("let s = URLSession.shared\n"))
    #expect(Self.acquiresRawSession("let s = URLSession(configuration: config)\n"))
    #expect(!Self.acquiresRawSession("WhelkURLSession(.shared)"))
    #expect(!Self.acquiresRawSession("urlSession: URLSession? = nil"))

    #expect(Self.takesRawSessionParameter("    urlSession: URLSession = .shared\n"))
    #expect(Self.takesRawSessionParameter("func f(urlSession: URLSession) async {\n"))
    #expect(!Self.takesRawSessionParameter("    urlSession: URLSession? = nil\n"))
    #expect(!Self.takesRawSessionParameter("    private let urlSession: WhelkURLSession\n"))
    #expect(!Self.takesRawSessionParameter("        let bytes: URLSession.AsyncBytes\n"))

    #expect(Self.unwrappedOverloads.contains { "try await session.data(from: url)".contains($0) })
    #expect(Self.unwrappedOverloads.contains { "session.dataTask(with: url)".contains($0) })
  }

  private static func declaresRawSessionProperty(_ text: String) -> Bool {
    text.split(whereSeparator: \.isNewline).contains { line in
      let trimmed = line.trimmingCharacters(in: .whitespaces)
      guard trimmed.contains(": URLSession") else { return false }
      guard
        let declaration = trimmed.range(
          of: #"(^|\s)(var|let) \w+: URLSession(?![\w.])"#,
          options: .regularExpression
        )
      else { return false }
      return !trimmed[declaration.upperBound...].hasPrefix("?")
    }
  }

  private static func takesRawSessionParameter(_ text: String) -> Bool {
    text.split(whereSeparator: \.isNewline).contains { line in
      let trimmed = line.trimmingCharacters(in: .whitespaces)
      guard
        let declaration = trimmed.range(
          of: #"(^|[(,] ?)\w+: URLSession(?![\w.])"#,
          options: .regularExpression
        )
      else { return false }
      return !trimmed[declaration.upperBound...].hasPrefix("?")
    }
  }

  private static func sends(_ text: String) -> Bool {
    text.contains(".data(for:") || text.contains(".bytes(for:")
  }

  private static func sendsOnSharedSession(_ text: String) -> Bool {
    text.contains("URLSession.shared.data(") || text.contains("URLSession.shared.bytes(")
  }

  private static func acquiresRawSession(_ text: String) -> Bool {
    text.contains("URLSession.shared") || text.contains("URLSession(configuration:")
  }

  private static let unwrappedOverloads = [
    ".data(from:", ".bytes(from:", ".dataTask(", ".downloadTask(",
    ".uploadTask(", ".download(", ".upload(",
  ]
}
