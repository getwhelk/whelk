import SwiftUI
import WhelkKit

struct SyncCircleInvite: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @AppStorage(SettingsKeys.syncEnabled) private var syncEnabled = false
  @AppStorage(SettingsKeys.syncInviteDismissed) private var dismissed = false
  @State private var circleExists: Bool?
  @State private var probed = false
  @State private var showLink = false

  private var hasServer: Bool { appEnvironment.whelkServer() != nil }
  private var shouldOffer: Bool { hasServer && !syncEnabled && !dismissed }

  var body: some View {
    if shouldOffer, let circleExists {
      Section {
        VStack(alignment: .leading, spacing: 8) {
          Text(circleExists ? "Join your sync circle" : "Sync across your devices")
            .font(WhelkFont.ui(15))
            .foregroundStyle(WhelkColor.foreground)
          Text(
            circleExists
              ? "Another of your devices already syncs chats through this server. Link this device to share its history, sealed end to end."
              : "Keep chats, settings and presets in step across your own devices, sealed end to end through the server you run."
          )
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.secondary)
          Button {
            if circleExists {
              showLink = true
            } else {
              startCircle()
            }
          } label: {
            Text(circleExists ? "Link this device" : "Turn on sync")
              .frame(maxWidth: .infinity)
          }
          .ledgerProminentButton()
          .accessibilityIdentifier("sync-invite-action")
          Button("Not now") { dismissed = true }
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.secondary)
            .accessibilityIdentifier("sync-invite-dismiss")
        }
        .padding(.vertical, 4)
        .listRowBackground(WhelkColor.surface)
        .accessibilityIdentifier("sync-invite")
      } header: {
        Text("Cross-device sync").ledgerSectionLabel()
      }
      .ledgerSheet(isPresented: $showLink) {
        NavigationStack {
          LinkDeviceView().environment(appEnvironment)
        }
      }
    } else {
      emptyProbe
    }
  }

  @ViewBuilder private var emptyProbe: some View {
    Color.clear
      .frame(height: 0)
      .listRowBackground(Color.clear)
      .listRowSeparator(.hidden)
      .accessibilityHidden(true)
      .task(id: shouldOffer) { await probe() }
  }

  private func probe() async {
    guard shouldOffer, !probed, let server = appEnvironment.whelkServer() else { return }
    probed = true
    do {
      circleExists = try await SyncClient.activity(baseURL: server.url, token: server.token)
    } catch {
      circleExists = nil
    }
  }

  private func startCircle() {
    let secrets = KeychainSecretStore()
    if (try? SyncKey.load(in: secrets)) ?? nil == nil {
      _ = try? SyncKey.mint(in: secrets)
    }
    syncEnabled = true
    appEnvironment.syncScheduler.refresh()
  }
}
