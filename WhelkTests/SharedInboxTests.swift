import Foundation
import Testing

@testable import Whelk

@Suite("Shared inbox")
struct SharedInboxTests {

  private func withInbox(_ body: (URL) throws -> Void) rethrows {
    let root = FileManager.default.temporaryDirectory
      .appendingPathComponent("whelk-inbox-test-\(UUID().uuidString)", isDirectory: true)
    defer { try? FileManager.default.removeItem(at: root) }
    try body(root)
  }

  private func file(_ name: String, _ kind: String = "image") -> SharedInbox.Drop.File {
    SharedInbox.Drop.File(
      kind: kind, mimeType: "image/png", filename: name, storedAs: UUID().uuidString + ".png"
    )
  }

  @Test("a drop round-trips text and bytes across the boundary")
  func roundTrip() throws {
    try withInbox { root in
      let bytes = Data([0x89, 0x50, 0x4E, 0x47])
      let id = try SharedInbox.write(
        text: "look at this", files: [(file("shot.png"), bytes)], in: root)

      let drop = try #require(SharedInbox.take(id: id, in: root))
      #expect(drop.text == "look at this")
      #expect(drop.files.count == 1)
      #expect(drop.files[0].0.filename == "shot.png")
      #expect(drop.files[0].1 == bytes)
    }
  }

  @Test("reading a drop deletes it")
  func readOnce() throws {
    try withInbox { root in
      let id = try SharedInbox.write(text: "once", files: [], in: root)
      #expect(SharedInbox.take(id: id, in: root) != nil)
      #expect(SharedInbox.take(id: id, in: root) == nil)
    }
  }

  @Test("two files with the same name both survive")
  func distinctStorage() throws {
    try withInbox { root in
      let id = try SharedInbox.write(
        text: nil,
        files: [
          (file("IMG_0001.jpg"), Data([1])),
          (file("IMG_0001.jpg"), Data([2])),
        ], in: root)
      let drop = try #require(SharedInbox.take(id: id, in: root))
      #expect(drop.files.count == 2)
      #expect(Set(drop.files.map(\.1)) == [Data([1]), Data([2])])
    }
  }

  @Test("an id that isn't a UUID names nothing")
  func rejectsTraversal() throws {
    try withInbox { root in
      #expect(SharedInbox.take(id: "../../etc/passwd", in: root) == nil)
      #expect(SharedInbox.take(id: "..", in: root) == nil)
      #expect(SharedInbox.take(id: "", in: root) == nil)
      #expect(FileManager.default.fileExists(atPath: root.path) == false)
    }
  }

  @Test("a manifest naming a path outside the drop is ignored")
  func rejectsEscapingManifest() throws {
    try withInbox { root in
      let id = UUID().uuidString
      let directory = root.appendingPathComponent(id, isDirectory: true)
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
      let escaping = SharedInbox.Drop(
        text: nil,
        files: [
          .init(kind: "image", mimeType: "image/png", filename: "x", storedAs: "../../secret")
        ]
      )
      try JSONEncoder().encode(escaping)
        .write(to: directory.appendingPathComponent(SharedInbox.manifestName))

      let drop = try #require(SharedInbox.take(id: id, in: root))
      #expect(drop.files.isEmpty)
    }
  }

  @Test("stale drops are swept, fresh ones are kept")
  func sweepsStaleDrops() throws {
    try withInbox { root in
      try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
      let stale = try SharedInbox.write(text: "old", files: [], in: root)
      let fresh = try SharedInbox.write(text: "new", files: [], in: root)
      try FileManager.default.setAttributes(
        [.modificationDate: Date(timeIntervalSinceNow: -48 * 60 * 60)],
        ofItemAtPath: root.appendingPathComponent(stale).path
      )

      SharedInbox.sweep(in: root)

      #expect(SharedInbox.take(id: stale, in: root) == nil)
      #expect(SharedInbox.take(id: fresh, in: root) != nil)
    }
  }

  @Test("bytes with no extension still name their own type")
  func sniffsMediaType() {
    #expect(SharedInbox.sniffedMIMEType(of: Data([0x89, 0x50, 0x4E, 0x47, 0x0D])) == "image/png")
    #expect(SharedInbox.sniffedMIMEType(of: Data([0xFF, 0xD8, 0xFF, 0xE0])) == "image/jpeg")
    #expect(SharedInbox.sniffedMIMEType(of: Data("GIF89a".utf8)) == "image/gif")
    #expect(SharedInbox.sniffedMIMEType(of: Data("%PDF-1.7".utf8)) == "application/pdf")

    var webp = Data("RIFF".utf8)
    webp.append(contentsOf: [0, 0, 0, 0])
    webp.append(Data("WEBPVP8 ".utf8))
    #expect(SharedInbox.sniffedMIMEType(of: webp) == "image/webp")

    var heic = Data([0, 0, 0, 0x20])
    heic.append(Data("ftypheic".utf8))
    #expect(SharedInbox.sniffedMIMEType(of: heic) == "image/heic")
  }

  @Test("bytes that name nothing are left to the caller")
  func sniffDeclinesToGuess() {
    #expect(SharedInbox.sniffedMIMEType(of: Data("just some text".utf8)) == nil)
    #expect(SharedInbox.sniffedMIMEType(of: Data()) == nil)
    #expect(SharedInbox.sniffedMIMEType(of: Data([0x89])) == nil)
  }

  @Test("without a container, writing fails rather than pretending")
  func noContainerThrows() {
    #expect(throws: SharedInbox.InboxError.noContainer) {
      _ = try SharedInbox.write(text: "x", files: [], in: nil)
    }
  }
}
