import Foundation
import Testing

@testable import Whelk

@Suite("Spotlight summaries never carry a transcript")
struct SpotlightSummaryTests {
  @Test("An agent summary is the first line of the instructions")
  func agentSummaryTakesFirstLine() {
    #expect(
      whelkAgentSummary(systemPrompt: "You are a careful editor.\nSecond line.\nThird line.")
        == "You are a careful editor.")
  }

  @Test("An agent summary trims whitespace")
  func agentSummaryTrims() {
    #expect(whelkAgentSummary(systemPrompt: "   spaced line   \nnext") == "spaced line")
  }

  @Test("An agent summary is cut to 160 characters")
  func agentSummaryCapsLength() {
    let long = String(repeating: "a", count: 300)
    #expect(whelkAgentSummary(systemPrompt: long).count == 160)
  }

  @Test("An empty instruction gives an empty summary")
  func agentSummaryEmpty() {
    #expect(whelkAgentSummary(systemPrompt: "") == "")
    #expect(whelkAgentSummary(systemPrompt: "\n\n") == "")
  }

  @Test("A Work session summary is the workspace's last path component")
  func workspaceSummaryTakesLastComponent() {
    #expect(whelkWorkspaceSummary(workspace: "/Users/dg/Projects/whelk") == "whelk")
    #expect(whelkWorkspaceSummary(workspace: "whelk") == "whelk")
  }

  @Test("No workspace gives an empty summary")
  func workspaceSummaryEmpty() {
    #expect(whelkWorkspaceSummary(workspace: nil) == "")
    #expect(whelkWorkspaceSummary(workspace: "") == "")
  }

  @Test("A trimmed title keeps real text and drops surrounding whitespace")
  func trimmedTitleKeepsText() {
    #expect(whelkTrimmedTitle("  Lease review  ") == "Lease review")
  }

  @Test("A blank title becomes nil, so the caller uses its fallback")
  func trimmedTitleBlankIsNil() {
    #expect(whelkTrimmedTitle("") == nil)
    #expect(whelkTrimmedTitle("   \n\t ") == nil)
  }

  @Test("A card summary is its status line, trimmed and capped")
  func cardSummaryTakesLine() {
    #expect(whelkCardSummary(line: "  Needs review  ", state: "open") == "Needs review")
    #expect(whelkCardSummary(line: String(repeating: "a", count: 300), state: "x").count == 160)
  }

  @Test("A card with no line falls back to its state")
  func cardSummaryFallsBackToState() {
    #expect(whelkCardSummary(line: "", state: "done") == "done")
    #expect(whelkCardSummary(line: "   ", state: "  open  ") == "open")
    #expect(whelkCardSummary(line: "", state: "") == "")
  }
}
