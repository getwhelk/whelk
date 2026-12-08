import Foundation
import Testing

enum PollBudget {
  static let turns = 500

  static let stepMilliseconds = 20

  static var step: Duration { .milliseconds(stepMilliseconds) }

  static var seconds: Int { turns * stepMilliseconds / 1000 }

  static func timedOut(_ what: String) -> Comment {
    Comment(
      rawValue:
        "\(what) did not arrive within \(seconds) seconds. That is a timeout rather than a missing request: the POST is fire-and-forget, so a loaded runner can delay it. Check the runner before the adapter."
    )
  }
}
