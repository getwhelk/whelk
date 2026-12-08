import Foundation
import Testing
import WhelkCore

@testable import Whelk

@Suite("The change set tree")
struct ChangeSetParityTests {
  private func fixture() throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/change-set.json")
    return try #require(
      try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
  }

  private func wire(_ stage: StageState) -> String {
    switch stage {
    case .staged: "staged"
    case .unstaged: "unstaged"
    case .partial: "partial"
    }
  }

  @Test func theChangeSetFoldsToTheSharedRows() throws {
    let root = try fixture()
    let body = String(
      decoding: try JSONSerialization.data(withJSONObject: root["change_set"]!), as: UTF8.self)
    let set = try #require(decodeChangeSet(body: body))
    #expect(set.branch == "feature/changes")
    #expect(set.repo == "owner/name")
    let rows = changeRows(files: set.files).map { row -> NSDictionary in
      [
        "path": row.path, "name": row.name, "depth": row.depth, "folder": row.folder,
        "status": row.status, "stage": wire(row.stage),
      ]
    }
    let expected = try #require(root["rows"] as? [NSDictionary])
    #expect(rows.count == 10)
    #expect(rows == expected)
  }

  @Test func thePatchSplitsIntoTheSharedHunks() throws {
    let root = try fixture()
    let hunksFixture = try #require(root["hunks"] as? [String: Any])
    let patch = try #require(hunksFixture["patch"] as? String)
    let split = try #require(hunksFixture["split"] as? [[String: Any]])
    let hunks = splitHunks(patch: patch)
    #expect(hunks.count == split.count)
    for (hunk, want) in zip(hunks, split) {
      #expect(Int(hunk.index) == want["index"] as? Int)
      #expect(hunk.header == want["header"] as? String)
      #expect(Int(hunk.additions) == want["additions"] as? Int)
      #expect(Int(hunk.deletions) == want["deletions"] as? Int)
      #expect(hunk.patch.hasPrefix("diff --git a/src/a.rs"))
      #expect(hunk.patch.contains(hunk.header))
    }
  }

  @Test func theRefsListingDecodesAndFilters() throws {
    let root = try fixture()
    let refsFixture = try #require(root["refs"] as? [String: Any])
    let listing = String(
      decoding: try JSONSerialization.data(withJSONObject: refsFixture["listing"]!),
      as: UTF8.self)
    let refs = try #require(decodeRefs(body: listing))
    #expect(refs.count == 3)
    #expect(refs.first { $0.current }?.name == "feature/changes")
    for key in ["filter", "filter_path"] {
      let spec = try #require(refsFixture[key] as? [String: Any])
      let query = try #require(spec["query"] as? String)
      let want = try #require(spec["names"] as? [String])
      #expect(filterRefs(refs: refs, query: query).map(\.name) == want)
    }
  }
}
