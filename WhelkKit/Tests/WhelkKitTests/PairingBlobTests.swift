import Foundation
import Testing

@testable import WhelkKit

@Suite("Pairing blob")
struct PairingBlobTests {

  private func pairURL(_ json: String) -> String {
    "whelk://pair?blob=\(Data(json.utf8).base64url)"
  }

  @Test("a full blob round-trips from a whelk:// URL, order preserved")
  func fullBlobFromURL() throws {
    let json =
      #"{"version":1,"name":"gpu-box","urls":["http://gpu-box:41234","http://100.64.0.3:41234","http://gpu-box.local:41234"],"token":"tok_abc"}"#
    let blob = try PairingBlob.decode(from: pairURL(json))
    #expect(blob.name == "gpu-box")
    #expect(blob.token == "tok_abc")
    #expect(blob.urls.count == 3)
    #expect(blob.resolvedURLs.map(\.absoluteString).first == "http://gpu-box:41234")
    #expect(blob.resolvedURLs.count == 3)
  }

  @Test("a bare base64url payload decodes the same as the wrapped URL")
  func bareBase64() throws {
    let json = #"{"version":1,"urls":["http://mac-studio.local:4096"]}"#
    let bare = Data(json.utf8).base64url
    let blob = try PairingBlob.decode(from: bare)
    #expect(blob.resolvedURLs.map(\.absoluteString) == ["http://mac-studio.local:4096"])
    #expect(blob.token == nil)
  }

  @Test("junk input is a malformed error, not a crash")
  func malformed() {
    #expect(throws: PairingError.malformed) { try PairingBlob.decode(from: "not a blob!!!") }
    #expect(throws: PairingError.malformed) {
      try PairingBlob.decode(from: "whelk://pair?blob=%%%")
    }
    #expect(throws: PairingError.malformed) { try PairingBlob.decode(from: "") }
  }

  @Test("an unknown version reports unsupportedVersion with the number")
  func unsupportedVersion() {
    let json = #"{"version":2,"urls":["http://gpu-box:41234"]}"#
    #expect(throws: PairingError.unsupportedVersion(2)) {
      try PairingBlob.decode(from: Data(json.utf8).base64url)
    }
  }

  @Test("a blob whose urls are all unusable reports noUsableURL")
  func noUsableURL() {
    let json = #"{"version":1,"urls":["","   "]}"#
    #expect(throws: PairingError.noUsableURL) {
      try PairingBlob.decode(from: Data(json.utf8).base64url)
    }
  }

  @Test("shared fixtures name the same backend")
  func sharedFixtures() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "blobs", withExtension: "jsonl", subdirectory: "Fixtures/pairing"
      ),
      "missing shared pairing fixtures"
    )
    let lines = try String(contentsOf: url, encoding: .utf8)
      .split(whereSeparator: \.isNewline)
      .filter { !$0.isEmpty }
    #expect(lines.count == 6)

    for line in lines {
      let sample = try JSONDecoder().decode(PairingSample.self, from: Data(line.utf8))
      let encoded = try JSONEncoder().encode(sample.blob).base64url
      if let expected = sample.error {
        #expect(expected == "unsupportedKind", "unknown expected error \(expected)")
        #expect(throws: PairingError.self, "\(sample.note)") {
          try PairingBlob.decode(from: encoded)
        }
      } else {
        let decoded = try PairingBlob.decode(from: encoded)
        let kind = try decoded.serverKind.get()
        #expect(kind.rawValue == sample.kind, "\(sample.note)")
      }
    }
  }

  @Test("a code naming the server does not decode as opencode")
  func hubIsNotOpencode() throws {
    let json = #"{"version":1,"urls":["http://gpu-box:7777"],"kind":"whelk_daemon"}"#
    let blob = try PairingBlob.decode(from: Data(json.utf8).base64url)
    #expect(try blob.serverKind.get() == .whelkHub)
  }

  @Test("an absent kind still means opencode")
  func absentKindIsOpencode() throws {
    let json = #"{"version":1,"urls":["http://gpu-box:41234"]}"#
    let blob = try PairingBlob.decode(from: Data(json.utf8).base64url)
    #expect(blob.kind == nil)
    #expect(try blob.serverKind.get() == .opencode)
  }

  @Test("the dsh harness is a kind this build pairs")
  func dshHarnessPairs() throws {
    let json = #"{"version":1,"urls":["http://hub.local:41235"],"kind":"acp_dsh"}"#
    let blob = try PairingBlob.decode(from: Data(json.utf8).base64url)
    #expect(try blob.serverKind.get() == .acpDsh)
  }

  @Test(
    "a kind this build cannot run is refused rather than defaulted",
    arguments: [
      "openai_compat",
      "pi",
      "holographic",
    ])
  func unsupportedKind(_ kind: String) {
    let json = #"{"version":1,"urls":["http://gpu-box:41234"],"kind":"\#(kind)"}"#
    #expect(throws: PairingError.unsupportedKind(kind)) {
      try PairingBlob.decode(from: Data(json.utf8).base64url)
    }
  }

  @Test("the refusal names what to do")
  func unsupportedKindCopy() {
    let message = PairingError.unsupportedKind("holographic").userMessage
    #expect(message.contains("Update the app"))
  }

  @Test("a code cannot ask the app to reach a scheme it has no business fetching")
  func nonHTTPCandidatesAreDropped() throws {
    let json = """
      {"version":1,"urls":["file:///etc/passwd","ftp://x.example","http://gpu-box:41234"]}
      """
    let blob = try PairingBlob.decode(from: Data(json.utf8).base64url)
    #expect(blob.resolvedURLs.map(\.absoluteString) == ["http://gpu-box:41234"])
  }

  @Test("a code whose addresses are all non-HTTP has none")
  func onlyNonHTTPIsNoUsableURL() {
    let json = #"{"version":1,"urls":["file:///etc/passwd"]}"#
    #expect(throws: PairingError.noUsableURL) {
      try PairingBlob.decode(from: Data(json.utf8).base64url)
    }
  }

  @Test("a code cannot turn the app into a network scanner")
  func candidatesAreCapped() throws {
    let many = (1...64).map { "http://10.0.0.\($0):41234" }
    let json = try String(
      decoding: JSONEncoder().encode(PairingBlob(urls: many)), as: UTF8.self
    )
    let blob = try PairingBlob.decode(from: Data(json.utf8).base64url)
    #expect(blob.resolvedURLs.count == PairingBlob.maxCandidates)
    #expect(blob.resolvedURLs.first?.absoluteString == "http://10.0.0.1:41234")
  }

  private struct PairingSample: Decodable {
    let blob: PairingBlob
    let kind: String?
    let error: String?
    let note: String
  }
}
