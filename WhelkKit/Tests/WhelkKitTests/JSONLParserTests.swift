import Foundation
import Testing

@testable import WhelkKit

private func parseJSONL(_ data: Data, chunkSize: Int = .max) -> [String] {
  var parser = JSONLParser()
  var lines: [String] = []
  var start = data.startIndex
  while start < data.endIndex {
    let end = data.index(start, offsetBy: chunkSize, limitedBy: data.endIndex) ?? data.endIndex
    lines += parser.feed(data[start..<end])
    start = end
  }
  lines += parser.finish()
  return lines
}

private func parseJSONL(_ text: String, chunkSize: Int = .max) -> [String] {
  parseJSONL(Data(text.utf8), chunkSize: chunkSize)
}

@Suite("JSONL parser")
struct JSONLParserTests {

  @Test("LF-terminated records are split one per line")
  func basicLines() {
    let lines = parseJSONL(#"{"type":"agent_start"}"# + "\n" + #"{"type":"turn_start"}"# + "\n")
    #expect(lines == [#"{"type":"agent_start"}"#, #"{"type":"turn_start"}"#])
  }

  @Test("final record without a trailing newline is emitted by finish()")
  func unterminatedFinalLine() {
    let lines = parseJSONL(#"{"type":"agent_start"}"# + "\n" + #"{"type":"agent_settled"}"#)
    #expect(lines == [#"{"type":"agent_start"}"#, #"{"type":"agent_settled"}"#])
  }

  @Test("a trailing CR is stripped (CRLF input)")
  func stripsTrailingCR() {
    let lines = parseJSONL("{\"a\":1}\r\n{\"b\":2}\r\n")
    #expect(lines == [#"{"a":1}"#, #"{"b":2}"#])
  }

  @Test("empty lines dispatch nothing")
  func emptyLinesSkipped() {
    let lines = parseJSONL("\n{\"a\":1}\n\n\n{\"b\":2}\n\n")
    #expect(lines == [#"{"a":1}"#, #"{"b":2}"#])
  }

  @Test("a bare CR does NOT terminate a record")
  func bareCRIsNotADelimiter() {
    let lines = parseJSONL("{\"a\":\"x\ry\"}\n")
    #expect(lines == ["{\"a\":\"x\ry\"}"])
  }

  @Test("U+2028 / U+2029 inside a string are NOT treated as newlines")
  func unicodeSeparatorsNotSplit() {
    let record = "{\"text\":\"line1\u{2028}line2\u{2029}end\"}"
    let lines = parseJSONL(record + "\n")
    #expect(lines == [record])
  }

  @Test(
    "chunk size never changes the result",
    arguments: [1, 2, 3, 7, 16, 64, 1024]
  )
  func chunkInvariance(chunkSize: Int) {
    let stream =
      [
        #"{"type":"session","version":3,"id":"abc","cwd":"/w"}"#,
        #"{"type":"agent_start"}"#,
        #"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"héllo 🐚"}}"#,
        #"{"type":"agent_settled"}"#,
      ].joined(separator: "\n") + "\n"
    let data = Data(stream.utf8)
    #expect(parseJSONL(data, chunkSize: chunkSize) == parseJSONL(data))
  }

  @Test("multi-byte UTF-8 split across a chunk boundary decodes intact")
  func splitUTF8() {
    let record = #"{"emoji":"🐚","reason":"ﬁ"}"#
    #expect(parseJSONL(record + "\n", chunkSize: 1) == [record])
  }

  @Test("bytes with no newline yet are buffered, not emitted")
  func incompleteLineBuffered() {
    var parser = JSONLParser()
    #expect(parser.feed(Array(#"{"partial":"#.utf8)).isEmpty)
    #expect(parser.feed(Array("true}\n".utf8)) == [#"{"partial":true}"#])
  }

  @Test("finish() on an empty buffer emits nothing")
  func finishEmpty() {
    var parser = JSONLParser()
    #expect(parser.feed(Array("{\"a\":1}\n".utf8)) == [#"{"a":1}"#])
    #expect(parser.finish().isEmpty)
  }
}
