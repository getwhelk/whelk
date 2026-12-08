import SwiftUI
import WhelkKit

/// The start-a-council picker (WHK-608): pick the endpoints, turn peer review
/// on or off, name the chairman, and see the N times spend and N times egress
/// before the council runs.
struct CouncilPickerSheet: View {
  let adapter: WhelkHubAdapter
  let prompt: String
  let onStarted: () -> Void

  @Environment(\.dismiss) private var dismiss
  @State private var seats: [CouncilSeatOption] = []
  @State private var selected: Set<String> = []
  @State private var review = false
  @State private var chairman: String?
  @State private var loading = true
  @State private var loadError: String?
  @State private var starting = false

  private var selectedSeats: [CouncilSeatOption] {
    seats.filter { selected.contains($0.server) }
  }

  private var cloudCount: Int {
    selectedSeats.filter { $0.exposure.lowercased() == "cloud" }.count
  }

  private var cost: CouncilCost {
    councilCost(
      seats: UInt32(selected.count),
      cloudSeats: UInt32(cloudCount),
      review: review,
      chairman: chairman != nil
    )
  }

  var body: some View {
    NavigationStack {
      Group {
        if loading {
          ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let loadError {
          ContentUnavailableView(
            "No endpoints", systemImage: "network.slash", description: SwiftUI.Text(loadError))
        } else {
          form
        }
      }
      .navigationTitle("Start a council")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Start") { start() }
            .disabled(selected.isEmpty || prompt.isEmpty || starting)
            .accessibilityIdentifier("council-start")
        }
      }
    }
    .task { await load() }
  }

  private var form: some View {
    Form {
      if prompt.isEmpty {
        Section {
          SwiftUI.Text("Type a prompt in the composer, then start the council.")
            .foregroundStyle(WhelkColor.foreground)
        }
      }
      Section("Seats") {
        ForEach(seats, id: \.server) { seat in
          Button {
            toggle(seat.server)
          } label: {
            HStack {
              Image(systemName: selected.contains(seat.server) ? "checkmark.square" : "square")
                .foregroundStyle(WhelkColor.accent)
              VStack(alignment: .leading, spacing: 2) {
                SwiftUI.Text(seat.server)
                  .font(.system(.body, design: .monospaced))
                  .foregroundStyle(WhelkColor.foreground)
                if let model = seat.models.first {
                  SwiftUI.Text(model)
                    .font(.system(.caption2, design: .monospaced))
                    .foregroundStyle(WhelkColor.secondary)
                }
              }
              Spacer()
              SwiftUI.Text(seat.exposure.uppercased())
                .font(.system(.caption2, design: .monospaced))
                .tracking(1.4)
                .foregroundStyle(
                  seat.exposure.lowercased() == "cloud" ? WhelkColor.work : WhelkColor.secondary)
            }
          }
          .buttonStyle(.plain)
          .disabled(seat.models.isEmpty)
        }
      }
      Section {
        Toggle("Peer review", isOn: $review)
        Picker("Chairman", selection: $chairman) {
          SwiftUI.Text("None").tag(String?.none)
          ForEach(selectedSeats, id: \.server) { seat in
            SwiftUI.Text(seat.server).tag(String?.some(seat.server))
          }
        }
      }
      Section("Cost") {
        LabeledContent("Model calls", value: "\(cost.callMultiplier)×")
        LabeledContent("Cloud seats", value: "\(cost.cloudSeats) of \(cost.seats)")
        SwiftUI.Text(
          "A council spends and sends a multiple of one turn. \(cost.callMultiplier) calls, \(cost.cloudSeats) leaving the perimeter."
        )
        .font(.footnote)
        .foregroundStyle(WhelkColor.secondary)
      }
      if let startError {
        Section {
          SwiftUI.Text(startError).foregroundStyle(WhelkColor.work)
        }
      }
    }
  }

  @State private var startError: String?

  private func toggle(_ server: String) {
    if selected.contains(server) {
      selected.remove(server)
      if chairman == server { chairman = selected.first }
    } else {
      selected.insert(server)
      if chairman == nil { chairman = server }
    }
  }

  private func load() async {
    loading = true
    do {
      seats = try await adapter.councilSeats()
      loadError =
        seats.isEmpty
        ? String(
          localized: "This server has no configured endpoints to fan to.",
          comment: "Shown in the council picker when the server reports no endpoints.")
        : nil
    } catch {
      loadError = String(
        localized: "Couldn't read the endpoints. Try again.",
        comment: "Shown in the council picker when the seat list could not be read.")
    }
    loading = false
  }

  private func start() {
    let picks = selectedSeats.compactMap { seat -> HubCouncilSeat? in
      guard let model = seat.models.first else { return nil }
      return HubCouncilSeat(server: seat.server, model: model)
    }
    guard !picks.isEmpty else { return }
    starting = true
    let text = prompt
    let review = review
    let chairman = chairman
    Task {
      do {
        try await adapter.startCouncil(text: text, seats: picks, review: review, chairman: chairman)
        onStarted()
        dismiss()
      } catch {
        startError = String(
          localized: "Couldn't start the council. Try again.",
          comment: "Shown in the council picker when starting the council failed.")
        starting = false
      }
    }
  }
}
