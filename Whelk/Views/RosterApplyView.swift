import SwiftUI
import WhelkKit

struct RosterApplyView: View {
  var rawCode: String
  var onDone: () -> Void

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var phase: Phase = .probing
  @State private var others: [Paired] = []
  @State private var unreachable: [String] = []
  @State private var unsupported: [String] = []
  @State private var teamPolicy: TeamPolicy?
  @State private var teamLabel: String?
  @State private var teamPresets: [WhelkCore.SharedPreset] = []
  @State private var teamPresetsRefused = 0
  @State private var teamOverlay: OverlayInvite?
  @State private var licenseNotice: String?

  enum Phase: Equatable {
    case probing
    case paired(Paired)
    case failed(String)
  }

  struct Paired: Equatable {
    let url: URL
    let index: Int
    let total: Int
    let token: String?
    let name: String?
    let kind: ServerKind
    let workspace: String?
  }

  var body: some View {
    Form {
      switch phase {
      case .probing:
        probingSection
      case .paired(let paired):
        pairedSection(paired)
      case .failed(let message):
        failureSection(message)
      }
    }
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 460, idealWidth: 500, minHeight: 320)
    #endif
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    .navigationTitle("Pair a server")
    .inlineNavigationTitle()
    .alert(
      "Servers added",
      isPresented: Binding(
        get: { licenseNotice != nil },
        set: {
          if !$0 {
            licenseNotice = nil
            onDone()
          }
        }
      )
    ) {
      Button("OK") {
        licenseNotice = nil
        onDone()
      }
    } message: {
      Text(licenseNotice ?? "")
    }
    .task(id: rawCode) { await probe() }
  }

  private var probingSection: some View {
    Section {
      HStack {
        ProgressView()
        Text("Trying your server's addresses…")
          .foregroundStyle(WhelkColor.foreground)
      }
    }
  }

  @ViewBuilder private func pairedSection(_ paired: Paired) -> some View {
    Section {
      if let name = paired.name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        LabeledContent("Server", value: name)
      }
      LabeledContent("Connected to") {
        Text(paired.url.absoluteString)
          .foregroundStyle(WhelkColor.secondary)
          .textSelection(.enabled)
      }
      if paired.total > 1 {
        Text("Reached on route \(paired.index + 1) of \(paired.total).")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      }
      if paired.token != nil {
        Label("Using the pairing code's access token.", systemImage: "key.fill")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
      }
      if let workspace = paired.workspace, !workspace.isEmpty {
        Label("Work runs in \(workspace) on that server.", systemImage: "folder")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("pair-workspace")
      }
      ServerExposureNotice(urlText: paired.url.absoluteString)

      if !others.isEmpty {
        VStack(alignment: .leading, spacing: 4) {
          Text("Also in this code").ledgerSectionLabel()
          ForEach(others, id: \.url) { server in
            Text(server.name ?? server.url.absoluteString)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.foreground)
          }
        }
      }
      if !unsupported.isEmpty {
        VStack(alignment: .leading, spacing: 4) {
          Text("This version can't add").ledgerSectionLabel()
          ForEach(unsupported, id: \.self) { name in
            Text(name)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.foreground)
          }
          Text("Update Whelk to add these.")
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
        }
      }
      if !unreachable.isEmpty {
        VStack(alignment: .leading, spacing: 4) {
          Text("Didn't answer").ledgerSectionLabel()
          ForEach(unreachable, id: \.self) { name in
            Text(name)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.foreground)
          }
        }
      }

      Button {
        let outcome = appEnvironment.applyRoster(
          ([paired] + others).map {
            (url: $0.url, token: $0.token, name: $0.name, kind: $0.kind, workspace: $0.workspace)
          },
          policy: teamPolicy,
          teamName: teamLabel,
          presets: teamPresets
        )
        joinTheOfferedNetwork()
        if teamPresetsRefused > 0 {
          licenseNotice = presetsRefusedSentence(
            refused: teamPresetsRefused, installed: outcome.presetsInstalled)
          return
        }
        if outcome.presetsInstalled > 0 {
          licenseNotice = presetSentence(outcome.presetsInstalled)
          return
        }
        onDone()
      } label: {
        Text(others.isEmpty ? "Use this server" : "Add these servers")
          .frame(maxWidth: .infinity)
      }
      .ledgerProminentButton()
      .accessibilityIdentifier("use-server-button")
    } header: {
      Text("Reachable")
    }
  }

  private func failureSection(_ message: String) -> some View {
    Section {
      Label {
        Text(message)
      } icon: {
        Image(systemName: "exclamationmark.triangle.fill")
      }
      .font(WhelkFont.text(.footnote))
      .foregroundStyle(WhelkColor.caution)
      .accessibilityIdentifier("pairing-error")
    }
  }

  private func probe() async {
    let decoded = decodePairingCode(raw: rawCode)
    guard let code = decoded.code else {
      phase = .failed(Self.sentence(for: decoded.problem))
      return
    }

    var found: [Paired] = []
    var unreachable: [String] = []
    var unsupported: [String] = []
    for entry in code.servers {
      let candidates = entry.urls.compactMap { URL(userEntered: $0) }
      guard let hit = await AgentRouteProber().firstReachable(of: candidates) else {
        unreachable.append(entry.name ?? entry.urls.first ?? "")
        continue
      }
      guard let kind = ServerKind.forPairing(wire: entry.kind) else {
        unsupported.append(entry.name ?? entry.urls.first ?? "")
        continue
      }
      found.append(
        Paired(
          url: hit.url,
          index: hit.index,
          total: candidates.count,
          token: entry.token,
          name: entry.name,
          kind: kind,
          workspace: entry.workspace
        ))
    }

    guard !found.isEmpty else {
      phase = .failed(
        String(
          localized:
            "None of that server's addresses answered. Check the server is running and you're on the same network or VPN, then pair again.",
          comment: "Shown when no address in a pairing code answered.")
      )
      return
    }
    self.unreachable = unreachable
    self.unsupported = unsupported
    teamPolicy = code.policy
    teamLabel = code.label
    teamPresets = code.presets
    teamPresetsRefused = Int(code.presetsRefused)
    teamOverlay = code.overlay
    others = Array(found.dropFirst())
    phase = .paired(found[0])
  }

  private func joinTheOfferedNetwork() {
    guard let invite = teamOverlay else { return }
    OverlayInviteStore.keep(invite)

    guard
      let server = (try? appEnvironment.servers.servers())?.first(where: { $0.kind == .whelkHub })
    else { return }
    let token = try? appEnvironment.servers.apiKey(for: server.id)
    let secrets = KeychainSecretStore(service: "app.whelk.server-api-key")
    guard let deviceID = try? OverlayKey.deviceIdentifier(in: secrets),
      let key = try? OverlayKey.loadOrCreate(in: secrets)
    else { return }
    Task {
      let status = await OverlayManager().join(
        server: server, token: token, deviceID: deviceID, privateKey: key,
        pinnedTo: invite)
      if case .refused(let sentence) = status { licenseNotice = sentence }
    }
  }

  private func presetSentence(_ count: Int) -> String {
    if count == 1 {
      return String(
        localized: "One preset was added.",
        comment: "Shown after a roster code installed exactly one of a team's presets."
      )
    }
    return String(
      localized: "\(count) presets were added.",
      comment: "Shown after a roster code installed two or more of a team's presets."
    )
  }

  private func presetsRefusedSentence(refused: Int, installed: Int) -> String {
    if installed == 0 {
      return String(
        localized:
          "This code's presets need a newer version of Whelk. The servers were added. Update the app and scan it again.",
        comment: "Shown when a roster code's presets are all from a newer build."
      )
    }
    return String(
      localized:
        "Some of this code's presets need a newer version of Whelk, so they were not added. The servers and the rest were. Update the app and scan it again.",
      comment: "Shown when some of a roster code's presets are from a newer build."
    )
  }

  static func sentence(for problem: PairingProblem?) -> String {
    switch problem {
    case .unsupportedVersion:
      return String(
        localized: "That pairing code is for a newer version of Whelk. Update the app to use it.",
        comment: "Shown when a pairing code's version is newer than this build understands."
      )
    case .noUsableUrl:
      return String(
        localized: "That pairing code has no usable server address. Regenerate it on your server.",
        comment: "Shown when a pairing code decodes but carries no reachable server address."
      )
    case .unsupportedKind(let kind):
      return String(
        localized:
          "That pairing code names a kind of server this version of Whelk doesn't run (\(kind)). Update the app, or pair a server it knows.",
        comment: "Shown when a pairing code names a backend this build does not support."
      )
    case .cloudKeyInCode:
      return String(
        localized:
          "That pairing code carries a cloud API key, which Whelk refuses to accept: a key in a code is billed to whoever made it. Ask for a code without one, and add your own key here.",
        comment:
          "Shown when a pairing code carries a cloud API key, which must never travel in a code."
      )
    case .tooManyEntries:
      return String(
        localized:
          "That pairing code names more servers or addresses than Whelk will accept from one code.",
        comment: "Shown when a pairing code exceeds the server or address bounds."
      )
    default:
      return String(
        localized:
          "That doesn't look like a Whelk pairing code. Copy it again, or scan the QR your server shows.",
        comment: "Shown when a pasted pairing code can't be decoded at all."
      )
    }
  }
}
