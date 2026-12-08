import SwiftUI
import WhelkKit

struct PrivateNetworkSection: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @State private var status: OverlayStatus = .off
  @State private var working = false

  private let manager = OverlayManager()

  var body: some View {
    Section {
      Text(status.sentence)
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)

      #if DIRECT_BUILD
        Text(
          "On this Mac, Whelk runs its private network as a system extension. macOS asks you to allow it in System Settings the first time you join."
        )
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)

        if case .needsApproval = status {
          Button("Open System Settings") { openExtensionSettings() }
            .accessibilityIdentifier("net-open-extension-settings")
            .disabled(working)
        }
      #endif

      if let server = whelkServer {
        HStack {
          Button("Join") {
            act {
              guard let deviceID else { return .refused(OverlayManager.noIdentity) }
              return await manager.join(
                server: server, token: token(for: server), deviceID: deviceID,
                privateKey: privateKey)
            }
          }
          .disabled(working)
          Button("Leave") {
            act {
              guard let deviceID else { return .refused(OverlayManager.noIdentity) }
              return await manager.leave(
                server: server, token: token(for: server), deviceID: deviceID, secrets: secrets)
            }
          }
          .disabled(working)
          Button("Open the port") { openPort(server) }
            .accessibilityIdentifier("net-open-port")
            .disabled(working)
        }
      } else {
        Text("Add a Whelk Server first.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
        Button("Open Settings") {
          appEnvironment.open(.settings(section: .server))
        }
        .accessibilityIdentifier("net-open-settings")
      }
    } header: {
      ledgerSectionHeader(
        "Private network",
        help:
          "In beta. One address for this device on a network only your own devices are on. Your server hands it out, and the key stays here. Your server carries traffic between your devices and can read it, the same trust you already place in it. Do not run this and Tailscale on the same device. Both hand out addresses from 100.64.0.0/10, so whichever route wins takes the other network with it, and the failure looks like Tailscale breaking. Add a Whelk Server first: a private network is one your server hands out addresses on."
      )
    }
    .task { status = await manager.status() }
  }

  #if DIRECT_BUILD
    @Environment(\.openURL) private var openURL

    private func openExtensionSettings() {
      if let url = URL(string: "x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
      {
        openURL(url)
      }
    }
  #endif

  private func openPort(_ server: ServerConfig) {
    working = true
    Task {
      let said = await OverlayEnrollment().openPort(
        baseURL: server.baseURL, token: token(for: server))
      status = .reported(said)
      working = false
    }
  }

  private func act(_ work: @escaping () async -> OverlayStatus) {
    working = true
    Task {
      status = await work()
      working = false
    }
  }

  private var whelkServer: ServerConfig? {
    (try? appEnvironment.servers.servers())?.first { $0.kind == .whelkHub }
  }

  private func token(for server: ServerConfig) -> String? {
    try? appEnvironment.servers.apiKey(for: server.id)
  }

  private var secrets: any SecretStore {
    KeychainSecretStore(service: "app.whelk.server-api-key")
  }

  private var deviceID: String? {
    try? OverlayKey.deviceIdentifier(in: secrets)
  }

  private var privateKey: String {
    (try? OverlayKey.loadOrCreate(in: secrets)) ?? ""
  }
}
