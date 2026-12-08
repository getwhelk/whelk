import Foundation

public struct JSONLParser: Sendable {
  private var buffer: [UInt8] = []

  public init() {}

  public mutating func feed(_ bytes: some Sequence<UInt8>) -> [String] {
    buffer.append(contentsOf: bytes)

    var lines: [String] = []
    while let lf = buffer.firstIndex(of: 0x0A) {
      if let line = decode(buffer[..<lf]) { lines.append(line) }
      buffer.removeFirst(lf + 1)
    }
    return lines
  }

  @discardableResult
  public mutating func finish() -> [String] {
    defer { buffer.removeAll() }
    if let line = decode(buffer[...]) { return [line] }
    return []
  }

  private func decode(_ bytes: ArraySlice<UInt8>) -> String? {
    var slice = bytes
    if slice.last == 0x0D { slice = slice.dropLast() }
    if slice.isEmpty { return nil }
    return String(decoding: slice, as: UTF8.self)
  }
}
