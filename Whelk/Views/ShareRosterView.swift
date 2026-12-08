import CoreImage.CIFilterBuiltins
import SwiftUI
import WhelkKit

struct ShareRosterView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var url: String?
  @State private var problem: String?
  @State private var shared: [ServerConfig] = []
  @State private var withheldKeys: [ServerConfig] = []

  @State private var lockServers = false
  @State private var includePresets = false
  @State private var allowlistText = ""

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          controls

          if let url {
            code(url)
          } else if let problem {
            Text(problem).foregroundStyle(WhelkColor.foreground)
          } else {
            Text(
              "Nothing to share yet. Add a server first, and this becomes a code somebody can scan."
            )
            .foregroundStyle(WhelkColor.foreground)
          }
        }
        .padding()
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .background(WhelkColor.background)
      .navigationTitle("Share your servers")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Done") { dismiss() }
        }
      }
    }
    .onAppear(perform: build)
  }

  @ViewBuilder
  private var controls: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("What this code asks for").ledgerSectionLabel()
      Toggle("Keep everyone on these servers", isOn: $lockServers)
      Toggle("Include my presets", isOn: $includePresets)
      VStack(alignment: .leading, spacing: 4) {
        Text("Connectors allowed, separated by commas. Leave empty for all.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
        TextField("github, notion", text: $allowlistText)
          .noAutocapitalization()
          .autocorrectionDisabled()
          .font(WhelkFont.data(12))
      }
      Text(
        "These are shared settings rather than locks. Whelk asks each device to follow them; it cannot make it."
      )
      .font(WhelkFont.text(.footnote))
      .foregroundStyle(WhelkColor.foreground)
    }
    .onChange(of: lockServers) { _, _ in build() }
    .onChange(of: allowlistText) { _, _ in build() }
    .onChange(of: includePresets) { _, _ in build() }
  }

  private var policy: TeamPolicy? {
    let allowlist =
      allowlistText
      .split(separator: ",")
      .map { $0.trimmingCharacters(in: .whitespaces) }
      .filter { !$0.isEmpty }
    let hasAllowlist = !allowlistText.trimmingCharacters(in: .whitespaces).isEmpty
    guard lockServers || hasAllowlist else { return nil }
    return TeamPolicy(
      setBy: nil,
      lockServers: lockServers,
      allowCloud: true,
      connectorAllowlist: hasAllowlist ? allowlist : nil
    )
  }

  @ViewBuilder
  private func code(_ url: String) -> some View {
    Text("Point another device's camera at this. It adds the servers below, and nothing else.")
      .foregroundStyle(WhelkColor.foreground)

    if let image = qrImage(url) {
      Image(decorative: image, scale: 1)
        .interpolation(.none)
        .resizable()
        .scaledToFit()
        .frame(maxWidth: 260)
        .padding(12)
        .background(.white)
        .frame(maxWidth: .infinity)
        .accessibilityLabel("Pairing code")
    } else {
      Text("This code is too large to show as a QR. Send the link below instead.")
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.foreground)
    }

    VStack(alignment: .leading, spacing: 6) {
      Text("Carries").ledgerSectionLabel()
      ForEach(shared) { server in
        Text("\(server.name), \(server.baseURL.host ?? server.baseURL.absoluteString)")
          .font(WhelkFont.data(12))
          .foregroundStyle(WhelkColor.secondary)
      }
    }

    if !withheldKeys.isEmpty {
      VStack(alignment: .leading, spacing: 6) {
        Text("Without their keys").ledgerSectionLabel()
        Text(
          "A cloud API key is billed to you and this code can be photographed, so these travel without one. Whoever scans it adds their own key."
        )
        .foregroundStyle(WhelkColor.foreground)
        ForEach(withheldKeys) { server in
          Text(server.name)
            .font(WhelkFont.data(12))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
    }

    ShareLink(item: url) {
      Label("Send the link instead", systemImage: "square.and.arrow.up")
    }
    .accessibilityIdentifier("share-roster-link")
  }

  private func overlayInvite() -> OverlayInvite? {
    OverlayInviteStore.kept()
  }

  private func sharablePresets() -> [WhelkCore.SharedPreset] {
    let stored = (try? appEnvironment.presets.presets()) ?? []
    return stored.compactMap { record in
      guard
        let shared = try? appEnvironment.presets.stampedForSharing(
          record, stamp: stampForExport)
      else { return nil }
      return WhelkCore.SharedPreset(
        version: UInt32(shared.version),
        name: shared.name,
        systemPrompt: shared.systemPrompt,
        modelId: shared.modelID,
        connectorIds: shared.connectorIDs,
        author: shared.author,
        exportedAt: Int64(shared.exportedAt.timeIntervalSince1970),
        origin: shared.origin,
        fingerprint: shared.fingerprint,
        signedBy: shared.signedBy,
        signature: shared.signature
      )
    }
  }

  private func build() {
    let servers = (try? appEnvironment.servers.servers()) ?? []
    let pairable = servers.filter {
      ($0.kind.isPairable || $0.kind.isChatBackend) && !$0.kind.isOnDevice
    }
    guard !pairable.isEmpty else { return }

    var entries: [RosterEntry] = []
    var carried: [ServerConfig] = []
    var withheld: [ServerConfig] = []
    for server in pairable {
      let isCloud = server.kind.isCloud
      if isCloud, (try? appEnvironment.servers.apiKey(for: server.id)) != nil {
        withheld.append(server)
      }
      let token: String?
      if isCloud {
        token = nil
      } else if server.kind.isAgentBackend {
        token = appEnvironment.agentToken(forHost: server.baseURL)
      } else {
        token = try? appEnvironment.servers.apiKey(for: server.id)
      }
      entries.append(
        RosterEntry(
          name: server.name,
          urls: [server.baseURL.absoluteString],
          token: token,
          kind: server.kind.rawValue,
          workspace: server.workspace,
          deviceKey: nil
        ))
      carried.append(server)
    }

    let carriedPresets = includePresets ? sharablePresets() : []
    let result = encodePairingCode(
      servers: entries, label: nil, policy: policy, presets: carriedPresets,
      overlay: overlayInvite())
    if let built = result.url {
      url = built
      problem = nil
      shared = carried
      withheldKeys = withheld
    } else {
      url = nil
      problem = sentence(for: result.problem)
    }
  }

  private func sentence(for problem: PairingProblem?) -> String {
    switch problem {
    case .tooManyEntries:
      return String(
        localized:
          "You have more servers or presets than one code can carry. Remove a few, turn off the presets, or share them in two codes.",
        comment:
          "Shown when the roster or the preset library exceeds what one pairing code may name."
      )
    case .cloudKeyInCode:
      return String(
        localized:
          "One of your servers carries a key that must not travel in a code. That is a bug in Whelk rather than a problem with your servers.",
        comment:
          "Shown if the core refuses a code because a cloud key reached it. Should be unreachable."
      )
    default:
      return String(
        localized:
          "Your servers couldn't be turned into a code. Check they have addresses Whelk can reach.",
        comment: "Shown when a roster cannot be encoded as a pairing code."
      )
    }
  }

  private func qrImage(_ text: String) -> CGImage? {
    let filter = CIFilter.qrCodeGenerator()
    filter.message = Data(text.utf8)
    filter.correctionLevel = "H"
    guard let output = filter.outputImage else { return nil }
    let scaled = output.transformed(by: CGAffineTransform(scaleX: 10, y: 10))
    return CIContext().createCGImage(scaled, from: scaled.extent)
  }
}
