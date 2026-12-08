import SwiftUI
import WhelkKit

struct MetricsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var metrics: [ModelMetrics] = []
  @State private var loaded = false
  @State private var unreadable = false
  @State private var hubSpend: [AppEnvironment.HubSpend] = []

  var body: some View {
    NavigationStack {
      Form {
        if unreadable {
          ContentUnavailableView(
            "Token usage can't be read",
            systemImage: "exclamationmark.triangle",
            description: Text(
              "The record could not be read, so the token figures are missing. Your conversations are unchanged."
            )
          )
        } else if metrics.isEmpty {
          ContentUnavailableView(
            "No model turns yet",
            systemImage: "chart.bar",
            description: Text(
              "Send a few messages and your per-model tokens, latency, and cost estimates show up here."
            )
          )
        } else {
          if let total = totalSpend {
            Section {
              LabeledContent("Estimated cloud spend", value: currency(total))
            } footer: {
              Text(
                "Estimated from published prices for cloud models, last checked \(ModelPricing.lastChecked.formatted(.dateTime.month(.wide).year())). Not a bill. Local models are free."
              )
            }
          }
          ForEach(metrics) { model in
            Section(
              model.model
                ?? String(
                  localized: "Unknown model",
                  comment: "A metrics section for turns that named no model.")
            ) {
              row("Turns", "\(model.turns)")
              row("Tokens (in / out)", "\(model.promptTokens) / \(model.completionTokens)")
              if let ttft = model.averageTTFT {
                row("Avg. time to first token", millis(ttft))
              }
              if let latency = model.averageLatency {
                row("Avg. response time", seconds(latency))
              }
              row("Error rate", percent(model.errorRate))
              if let spend = spend(for: model) {
                row("Est. spend", currency(spend))
              }
            }
          }
        }
        if !hubSpend.isEmpty {
          Section {
            ForEach(hubSpend) { spend in
              LabeledContent(spend.title, value: spend.spent)
              if let loop = spend.loop {
                row("Loop cap", loop.cap)
                row("Used by the loop", loop.used)
              }
            }
          } header: {
            Text("Connector spend")
          } footer: {
            Text(
              "Reported by each Whelk Server for a session it still holds. It is in the connector's own unit of account, so it is never combined with the cloud estimate, and a session the server has ended reports nothing."
            )
          }
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 460, idealWidth: 520, minHeight: 400)
      #endif
      .navigationTitle("Usage")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .task {
        guard !loaded else { return }
        loaded = true
        let store = appEnvironment.conversations
        let folded = await Task.detached { () -> [ModelMetrics]? in
          guard let records = try? store.allEvents(),
            let rows = try? RustProjector.timedForCore(records)
          else { return nil }
          return foldMetrics(events: rows)
        }.value
        metrics = folded ?? []
        unreadable = folded == nil
        hubSpend = await appEnvironment.hubSpend()
      }
    }
  }

  private func row(_ label: LocalizedStringKey, _ value: String) -> some View {
    LabeledContent(label, value: value)
  }

  private func spend(for model: ModelMetrics) -> Double? {
    ModelPricing.spend(
      model: model.model,
      promptTokens: model.promptTokens,
      completionTokens: model.completionTokens
    )
  }

  private var totalSpend: Double? {
    let total = metrics.compactMap(spend).reduce(0, +)
    return total > 0 ? total : nil
  }

  private func millis(_ seconds: TimeInterval) -> String {
    Measurement(value: seconds * 1000, unit: UnitDuration.milliseconds)
      .formatted(
        .measurement(width: .abbreviated, numberFormatStyle: .number.precision(.fractionLength(0))))
  }

  private func seconds(_ seconds: TimeInterval) -> String {
    Measurement(value: seconds, unit: UnitDuration.seconds)
      .formatted(
        .measurement(width: .abbreviated, numberFormatStyle: .number.precision(.fractionLength(2))))
  }

  private func percent(_ rate: Double) -> String {
    rate.formatted(.percent.precision(.fractionLength(0)))
  }

  private func currency(_ value: Double) -> String {
    value < 0.01
      ? "~$" + String(format: "%.4f", value)
      : "~$" + String(format: "%.2f", value)
  }
}

extension ModelMetrics: Identifiable {
  public var id: String { "\(server ?? "")\u{1F}\(model ?? "")" }

  var averageLatency: TimeInterval? {
    latencySampleCount > 0
      ? Double(totalLatencyMs) / Double(latencySampleCount) / 1000 : nil
  }

  var averageTTFT: TimeInterval? {
    ttftSampleCount > 0 ? Double(totalTtftMs) / Double(ttftSampleCount) / 1000 : nil
  }

  var errorRate: Double {
    turns > 0 ? Double(erroredTurns) / Double(turns) : 0
  }
}
