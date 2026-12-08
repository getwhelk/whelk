import SwiftUI
import WhelkKit

struct DevicesView: View {
  let conversationID: ConversationID

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @State private var state: LoadState = .loading

  private enum LoadState {
    case loading
    case noServer
    case loaded([DeviceSummary])
    case failed
  }

  var body: some View {
    NavigationStack {
      content
        .navigationTitle("Devices")
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Done") { dismiss() }
          }
        }
        .task { await load() }
    }
    #if os(macOS)
      .frame(minWidth: 420, idealWidth: 460, minHeight: 360)
    #endif
  }

  @ViewBuilder private var content: some View {
    switch state {
    case .loading:
      ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
    case .noServer:
      ContentUnavailableView {
        Label("No server yet", systemImage: "laptopcomputer.and.iphone")
      } description: {
        Text("Add a Whelk Server to see the devices it can wake for this session.")
      }
    case .failed:
      ContentUnavailableView {
        Label("Can't reach your server", systemImage: "laptopcomputer.and.iphone")
      } description: {
        Text("The server did not answer. Check that it is on, then try again.")
      }
    case .loaded(let devices) where devices.isEmpty:
      ContentUnavailableView {
        Label("No devices yet", systemImage: "laptopcomputer.and.iphone")
      } description: {
        Text("No device has turned on wake for this server.")
      }
    case .loaded(let devices):
      Form {
        Section {
          ForEach(Array(devices.enumerated()), id: \.offset) { _, device in
            VStack(alignment: .leading, spacing: 2) {
              SwiftUI.Text(label(for: device.kind))
                .foregroundStyle(WhelkColor.foreground)
              SwiftUI.Text(detail(for: device))
                .font(WhelkFont.text(.footnote))
                .foregroundStyle(WhelkColor.secondary)
            }
          }
        } header: {
          SwiftUI.Text("The devices this server can wake for the session.")
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
      #endif
    }
  }

  private func load() async {
    do {
      guard let devices = try await appEnvironment.fetchDevices(for: conversationID) else {
        state = .noServer
        return
      }
      state = .loaded(devices)
    } catch {
      state = .failed
    }
  }

  private func label(for kind: DeviceSummary.Kind) -> String {
    switch kind {
    case .apns:
      return String(
        localized: "Apple device", comment: "A device kind in the session devices list.")
    case .unifiedPush:
      return String(
        localized: "Android or desktop device",
        comment: "A device kind in the session devices list.")
    case .unknown:
      return String(
        localized: "Device", comment: "A device of an unknown kind in the devices list.")
    }
  }

  private func detail(for device: DeviceSummary) -> String {
    let added = String(localized: "Added", comment: "Prefix before the date a device was added.")
    let when = device.registeredAt.formatted(date: .abbreviated, time: .omitted)
    if device.bundleID.isEmpty {
      return "\(added) \(when)"
    }
    return "\(device.bundleID) · \(added) \(when)"
  }
}
