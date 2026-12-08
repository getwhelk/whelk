import Foundation
import WhelkKit

public enum UnifiedDiffParser {
  public static func parse(_ raw: String) -> [FileDiff] {
    parseUnifiedDiff(raw: raw).map {
      FileDiff(
        file: $0.file,
        patch: $0.patch,
        additions: Int64($0.additions),
        deletions: Int64($0.deletions),
        status: $0.status
      )
    }
  }
}
