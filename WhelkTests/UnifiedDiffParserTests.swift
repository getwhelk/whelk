import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Unified diff parser")
struct UnifiedDiffParserTests {

  @Test("a modified file: path, counts, modified status")
  func modified() {
    let raw = """
      diff --git a/src/main.swift b/src/main.swift
      index 1111111..2222222 100644
      --- a/src/main.swift
      +++ b/src/main.swift
      @@ -1,3 +1,4 @@
       let a = 1
      -let b = 2
      +let b = 3
      +let c = 4
      """
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.count == 1)
    let d = diffs[0]
    #expect(d.file == "src/main.swift")
    #expect(d.status == "modified")
    #expect(d.additions == 2)
    #expect(d.deletions == 1)
    #expect(d.patch.hasPrefix("diff --git a/src/main.swift"))
  }

  @Test("an added file resolves its path from the +++ side")
  func added() {
    let raw = """
      diff --git a/new.txt b/new.txt
      new file mode 100644
      index 0000000..3333333
      --- /dev/null
      +++ b/new.txt
      @@ -0,0 +1,2 @@
      +hello
      +world
      """
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.count == 1)
    #expect(diffs[0].file == "new.txt")
    #expect(diffs[0].status == "added")
    #expect(diffs[0].additions == 2)
    #expect(diffs[0].deletions == 0)
  }

  @Test("a deleted file falls back to the --- side path (+++ is /dev/null)")
  func deleted() {
    let raw = """
      diff --git a/gone.txt b/gone.txt
      deleted file mode 100644
      index 4444444..0000000
      --- a/gone.txt
      +++ /dev/null
      @@ -1,2 +0,0 @@
      -line one
      -line two
      """
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.count == 1)
    #expect(diffs[0].file == "gone.txt")
    #expect(diffs[0].status == "deleted")
    #expect(diffs[0].additions == 0)
    #expect(diffs[0].deletions == 2)
  }

  @Test("multiple files split at each diff --git boundary")
  func multiFile() {
    let raw = """
      diff --git a/one.txt b/one.txt
      index aaa..bbb 100644
      --- a/one.txt
      +++ b/one.txt
      @@ -1 +1 @@
      -old
      +new
      diff --git a/two.txt b/two.txt
      new file mode 100644
      --- /dev/null
      +++ b/two.txt
      @@ -0,0 +1 @@
      +fresh
      """
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.map(\.file) == ["one.txt", "two.txt"])
    #expect(diffs[0].status == "modified")
    #expect(diffs[1].status == "added")
    #expect(diffs[1].additions == 1)
  }

  @Test("the mock server's minimal hunk-less diff still parses")
  func minimalMockShape() {
    let raw = "diff --git a/README.md b/README.md\n+mock change\n"
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.count == 1)
    #expect(diffs[0].file == "README.md")
    #expect(diffs[0].additions == 1)
    #expect(diffs[0].status == "modified")
  }

  @Test("hunk-body lines that look like ---/+++ markers are counted, not misread")
  func markerLookalikesInHunkBody() {
    let raw = """
      diff --git a/d.txt b/d.txt
      --- a/d.txt
      +++ b/d.txt
      @@ -1,2 +1,2 @@
      --- nested removal line
      +++ nested addition line
      """
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.count == 1)
    #expect(diffs[0].file == "d.txt")
    #expect(diffs[0].additions == 1)
    #expect(diffs[0].deletions == 1)
  }

  @Test("an empty diff yields no files")
  func empty() {
    #expect(UnifiedDiffParser.parse("").isEmpty)
    #expect(UnifiedDiffParser.parse("\n\n").isEmpty)
  }

  @Test("a path with a trailing tab-timestamp is trimmed")
  func tabTimestamp() {
    let raw = """
      diff --git a/notes.md b/notes.md
      --- a/notes.md\t2026-07-24 10:00:00.000
      +++ b/notes.md\t2026-07-24 10:01:00.000
      @@ -1 +1 @@
      -a
      +b
      """
    let diffs = UnifiedDiffParser.parse(raw)
    #expect(diffs.count == 1)
    #expect(diffs[0].file == "notes.md")
  }
}
