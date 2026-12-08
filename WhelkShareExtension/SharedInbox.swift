import Foundation

enum SharedInbox {
  static let appGroupID = "group.app.whelk.Whelk"

  struct Drop: Codable {
    var text: String?
    var files: [File]

    struct File: Codable {
      var kind: String
      var mimeType: String
      var filename: String?
      var storedAs: String
    }
  }

  enum InboxError: Error {
    case noContainer
  }

  static var containerURL: URL? {
    FileManager.default
      .containerURL(forSecurityApplicationGroupIdentifier: appGroupID)?
      .appendingPathComponent("share-inbox", isDirectory: true)
  }

  static func write(
    text: String?,
    files: [(Drop.File, Data)],
    in container: URL? = containerURL
  ) throws -> String {
    guard let container else { throw InboxError.noContainer }
    let id = UUID().uuidString
    let directory = container.appendingPathComponent(id, isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)

    for (file, data) in files {
      try data.write(
        to: directory.appendingPathComponent(file.storedAs),
        options: [.completeFileProtection]
      )
    }
    let drop = Drop(text: text, files: files.map(\.0))
    try JSONEncoder().encode(drop).write(
      to: directory.appendingPathComponent(manifestName),
      options: [.completeFileProtection]
    )
    return id
  }

  static func take(
    id: String,
    in container: URL? = containerURL
  ) -> (text: String?, files: [(Drop.File, Data)])? {
    guard UUID(uuidString: id) != nil, let container else { return nil }
    let directory = container.appendingPathComponent(id, isDirectory: true)
    defer { try? FileManager.default.removeItem(at: directory) }

    guard let manifest = try? Data(contentsOf: directory.appendingPathComponent(manifestName)),
      let drop = try? JSONDecoder().decode(Drop.self, from: manifest)
    else { return nil }

    var files: [(Drop.File, Data)] = []
    for file in drop.files {
      guard !file.storedAs.contains("/"), file.storedAs != "..",
        let data = try? Data(contentsOf: directory.appendingPathComponent(file.storedAs))
      else { continue }
      files.append((file, data))
    }
    return (drop.text, files)
  }

  static func sweep(
    olderThan maxAge: TimeInterval = 24 * 60 * 60,
    now: Date = Date(),
    in container: URL? = containerURL
  ) {
    guard let container else { return }
    let entries =
      (try? FileManager.default.contentsOfDirectory(
        at: container,
        includingPropertiesForKeys: [.contentModificationDateKey],
        options: [.skipsHiddenFiles]
      )) ?? []
    for entry in entries {
      let modified = (try? entry.resourceValues(forKeys: [.contentModificationDateKey]))?
        .contentModificationDate
      guard let modified, now.timeIntervalSince(modified) > maxAge else { continue }
      try? FileManager.default.removeItem(at: entry)
    }
  }

  static let manifestName = "drop.json"

  static func sniffedMIMEType(of data: Data) -> String? {
    func matches(_ bytes: [UInt8], at offset: Int = 0) -> Bool {
      guard data.count >= offset + bytes.count else { return false }
      let start = data.index(data.startIndex, offsetBy: offset)
      return Array(data[start..<data.index(start, offsetBy: bytes.count)]) == bytes
    }
    if matches([0x89, 0x50, 0x4E, 0x47]) { return "image/png" }
    if matches([0xFF, 0xD8, 0xFF]) { return "image/jpeg" }
    if matches(Array("GIF8".utf8)) { return "image/gif" }
    if matches(Array("RIFF".utf8)), matches(Array("WEBP".utf8), at: 8) { return "image/webp" }
    if matches(Array("ftyp".utf8), at: 4) {
      if matches(Array("heic".utf8), at: 8) || matches(Array("heix".utf8), at: 8) {
        return "image/heic"
      }
      if matches(Array("mif1".utf8), at: 8) { return "image/heif" }
    }
    if matches(Array("%PDF".utf8)) { return "application/pdf" }
    return nil
  }
}
