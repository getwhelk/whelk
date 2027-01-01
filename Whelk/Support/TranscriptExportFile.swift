import Foundation
import WhelkCore

enum TranscriptExportFile {
  private static var directory: URL {
    FileManager.default.temporaryDirectory
      .appendingPathComponent("exports", isDirectory: true)
  }

  static func clear() {
    let manager = FileManager.default
    guard
      let held = try? manager.contentsOfDirectory(
        at: directory, includingPropertiesForKeys: nil)
    else { return }
    for file in held { try? manager.removeItem(at: file) }
  }

  static func write(title: String, body: String, fileExtension: String) throws -> URL {
    clear()
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let file =
      directory
      .appendingPathComponent(safeFileName(title: title))
      .appendingPathExtension(fileExtension)
    try body.write(to: file, atomically: true, encoding: .utf8)
    return file
  }
}
