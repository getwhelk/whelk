import SwiftUI
import WhelkKit

struct WorkTurnSummaryRow<Approval: View>: View {
  let turn: WorkTurn
  let messages: [TranscriptMessage]
  @ViewBuilder var approval: Approval

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      approval
      HStack(spacing: 8) {
        Image(systemName: icon)
          .foregroundStyle(tint)
          .symbolEffect(.pulse, isActive: isLive && !reduceMotion)
          .accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 2) {
          status
          HStack(spacing: 6) {
            SwiftUI.Text("tools: \(Int(turn.tools))")
            if turn.failed > 0 {
              SwiftUI.Text("failed: \(Int(turn.failed))")
                .foregroundStyle(WhelkColor.danger)
            }
          }
          .font(WhelkFont.data(10))
          .textCase(.uppercase)
          .foregroundStyle(WhelkColor.secondary)
        }
        Spacer(minLength: 8)
      }
      .padding(10)
      .frame(maxWidth: .infinity, alignment: .leading)
      .overlay(alignment: .leading) {
        Rectangle().fill(WhelkColor.work).frame(width: 2)
      }
      .ledgerCard()
      .accessibilityElement(children: .combine)
      .accessibilityIdentifier("work-turn-summary")
    }
  }

  @ViewBuilder private var status: some View {
    switch turn.phase {
    case .runningTool:
      HStack(spacing: 6) {
        if let tool = liveTool {
          SwiftUI.Text(tool.name)
            .font(WhelkFont.mono(.callout))
            .lineLimit(1)
            .truncationMode(.middle)
        }
        SwiftUI.Text("calling…")
          .font(WhelkFont.text(.callout))
      }
    case .awaitingApproval:
      SwiftUI.Text("Waiting for you")
        .font(WhelkFont.text(.callout))
    case .working:
      SwiftUI.Text("Working…")
        .font(WhelkFont.text(.callout))
    case .done:
      SwiftUI.Text("done")
        .font(WhelkFont.text(.callout))
    case .stopped:
      SwiftUI.Text("stopped")
        .font(WhelkFont.text(.callout))
    }
  }

  private var liveTool: TranscriptMessage.ToolCallView? {
    guard let step = turn.liveTool, messages.indices.contains(Int(step.message)) else {
      return nil
    }
    let segments = messages[Int(step.message)].segments
    guard segments.indices.contains(Int(step.step)),
      case .toolCall(let call) = segments[Int(step.step)]
    else { return nil }
    return call
  }

  private var isLive: Bool {
    switch turn.phase {
    case .working, .runningTool, .awaitingApproval: true
    case .done, .stopped: false
    }
  }

  private var icon: String {
    switch turn.phase {
    case .working, .runningTool: "wrench.and.screwdriver"
    case .awaitingApproval: "hand.raised.fill"
    case .done: "checkmark.circle.fill"
    case .stopped: "stop.circle"
    }
  }

  private var tint: Color {
    switch turn.phase {
    case .awaitingApproval: WhelkColor.accent
    case .done: WhelkColor.success
    case .working, .runningTool, .stopped: WhelkColor.inFlight
    }
  }
}
