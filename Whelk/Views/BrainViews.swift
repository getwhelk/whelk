import SwiftUI
import WhelkKit

extension Array where Element == TranscriptMessage {
  var brainCalls: [BrainCall] {
    lazy.flatMap(\.segments).compactMap { segment -> BrainCall? in
      guard case .toolCall(let call) = segment, let result = call.result,
        brainAnswer(name: call.name, result: result) != nil
      else { return nil }
      return BrainCall(name: call.name, result: result)
    }
  }
}

extension TranscriptMessage {
  func citedBrainFacts(in calls: [BrainCall]) -> [BrainFact] {
    guard !calls.isEmpty else { return [] }
    let text = segments.compactMap { segment -> String? in
      if case .text(let text) = segment { return text }
      return nil
    }.joined(separator: "\n")
    return brainCitations(text: text, calls: calls)
  }
}

struct BrainFactsView: View {
  let facts: [BrainFact]
  var entities: [BrainEntity] = []
  var cited = false
  var abstained = false
  var reason: String?

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Label(
        cited ? "Cited from the org brain, on your server" : "Org brain, on your server",
        systemImage: "building.2"
      )
      .font(WhelkFont.text(.caption))
      .foregroundStyle(WhelkColor.secondary)
      if abstained {
        SwiftUI.Text(brainAbstainLine(reason: reason))
          .font(WhelkFont.text(.callout))
          .foregroundStyle(WhelkColor.foreground)
      } else {
        ForEach(entities, id: \.name) { entity in
          SwiftUI.Text(entity.summary.map { "\(entity.name): \($0)" } ?? entity.name)
            .font(WhelkFont.text(.callout))
            .foregroundStyle(WhelkColor.foreground)
        }
        ForEach(facts, id: \.id) { fact in
          VStack(alignment: .leading, spacing: 2) {
            SwiftUI.Text(fact.text)
              .font(WhelkFont.text(.callout))
              .foregroundStyle(WhelkColor.foreground)
            SwiftUI.Text(factValidity(validAt: fact.validAt, invalidAt: fact.invalidAt).label)
              .font(WhelkFont.text(.caption))
              .foregroundStyle(WhelkColor.secondary)
            ForEach(Array(fact.sources.enumerated()), id: \.offset) { _, source in
              SwiftUI.Text(brainSourceLine(source: source))
                .font(WhelkFont.data(10))
                .foregroundStyle(WhelkColor.secondary)
                .textSelection(.enabled)
            }
          }
          .accessibilityElement(children: .combine)
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(10)
    .ledgerCard()
  }
}
