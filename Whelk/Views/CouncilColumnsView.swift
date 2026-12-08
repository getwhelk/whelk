import SwiftUI
import WhelkKit

/// The council render (WHK-608): the seats side by side, each opinion in its
/// own column with its exposure badge, then the anonymized rankings, then the
/// chairman synthesis. A column whose seat failed shows the per-column error
/// in place of an answer, so a dead endpoint never hides the rest.
struct CouncilColumnsView: View {
  let council: CouncilView
  let messages: [TranscriptMessage]

  private func message(_ id: MessageID) -> TranscriptMessage? {
    messages.first { $0.id == id }
  }

  private func exposure(of server: String) -> String? {
    council.seats.first { $0.server == server }?.exposure
  }

  private func model(of server: String) -> String? {
    council.seats.first { $0.server == server }?.model
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("Council")
        .font(.system(.caption2, design: .monospaced))
        .textCase(.uppercase)
        .tracking(1.4)
        .foregroundStyle(WhelkColor.secondary)

      ScrollView(.horizontal, showsIndicators: false) {
        HStack(alignment: .top, spacing: 12) {
          ForEach(council.opinions, id: \.messageID) { column in
            CouncilColumnCard(
              server: column.server,
              model: model(of: column.server),
              exposure: exposure(of: column.server),
              message: message(column.messageID)
            )
          }
        }
      }

      if !council.rankings.isEmpty {
        CouncilRankingsView(rankings: council.rankings)
      }

      if let synthesisID = council.synthesis, let synthesis = message(synthesisID) {
        CouncilSynthesisView(
          server: council.chairman,
          message: synthesis
        )
      }
    }
    .padding(.vertical, 8)
  }
}

private struct CouncilColumnCard: View {
  let server: String
  let model: String?
  let exposure: String?
  let message: TranscriptMessage?

  private var isCloud: Bool { exposure?.lowercased() == "cloud" }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(spacing: 8) {
        if isCloud {
          Rectangle().fill(WhelkColor.work).frame(width: 2, height: 14)
        }
        Text(server)
          .font(.system(.footnote, design: .monospaced))
          .foregroundStyle(WhelkColor.foreground)
        Spacer(minLength: 0)
        Text(exposure ?? "")
          .font(.system(.caption2, design: .monospaced))
          .textCase(.uppercase)
          .tracking(1.4)
          .foregroundStyle(isCloud ? WhelkColor.work : WhelkColor.secondary)
      }
      if let model {
        Text(model)
          .font(.system(.caption2, design: .monospaced))
          .foregroundStyle(WhelkColor.secondary)
      }
      Rectangle().fill(WhelkColor.hairline).frame(height: 1)
      if let message, !message.text.isEmpty {
        Text(message.text)
          .font(.body)
          .foregroundStyle(WhelkColor.foreground)
          .textSelection(.enabled)
      } else if let error = message?.error {
        Text(error.displayMessage)
          .font(.callout)
          .foregroundStyle(WhelkColor.foreground)
      } else {
        Text("Waiting for an answer.")
          .font(.callout)
          .foregroundStyle(WhelkColor.foreground)
      }
    }
    .padding(12)
    .frame(width: 260, alignment: .leading)
    .background(WhelkColor.surface, in: Rectangle())
    .overlay(Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
  }
}

private struct CouncilRankingsView: View {
  let rankings: [CouncilRanking]

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text("Peer review")
        .font(.system(.caption2, design: .monospaced))
        .textCase(.uppercase)
        .tracking(1.4)
        .foregroundStyle(WhelkColor.secondary)
      ForEach(rankings, id: \.ranker) { ranking in
        HStack(alignment: .firstTextBaseline, spacing: 6) {
          Text(ranking.ranker)
            .font(.system(.caption, design: .monospaced))
            .foregroundStyle(WhelkColor.foreground)
          Text(ranking.ranked.joined(separator: " > "))
            .font(.system(.caption, design: .monospaced))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(12)
    .background(WhelkColor.surface, in: Rectangle())
    .overlay(Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
  }
}

private struct CouncilSynthesisView: View {
  let server: String?
  let message: TranscriptMessage

  var body: some View {
    HStack(alignment: .top, spacing: 0) {
      Rectangle().fill(WhelkColor.accent).frame(width: 2)
      VStack(alignment: .leading, spacing: 8) {
        HStack(spacing: 8) {
          Text("Synthesis")
            .font(.system(.caption2, design: .monospaced))
            .textCase(.uppercase)
            .tracking(1.4)
            .foregroundStyle(WhelkColor.secondary)
          if let server {
            Text(server)
              .font(.system(.caption2, design: .monospaced))
              .foregroundStyle(WhelkColor.secondary)
          }
        }
        if !message.text.isEmpty {
          Text(message.text)
            .font(.body)
            .foregroundStyle(WhelkColor.foreground)
            .textSelection(.enabled)
        } else if let error = message.error {
          Text(error.displayMessage)
            .font(.callout)
            .foregroundStyle(WhelkColor.foreground)
        }
      }
      .padding(12)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(WhelkColor.surface, in: Rectangle())
    .overlay(Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
  }
}
