import SwiftUI
import WhelkKit

struct ConnectorsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  let conversationID: ConversationID

  @State private var connectors: [WhelkHubAdapter.ConnectorInfo] = []
  @State private var mcpServers: [WhelkHubAdapter.NamedMcpServer] = []
  @State private var brought = WhelkHubAdapter.BroughtConnectors(gatewayEnabled: false, brought: [])
  @State private var loaded = false
  @State private var readOnly = false
  @State private var loadFailed = false
  @State private var loadError: String?
  @State private var toggleError: String?
  @State private var presetLeftOff: Set<String> = []
  @State private var presetNotOffered: [String] = []
  @State private var detailConnector: WhelkHubAdapter.ConnectorInfo?

  var body: some View {
    NavigationStack {
      Group {
        if connectors.isEmpty && brought.brought.isEmpty && mcpServers.isEmpty {
          ContentUnavailableView {
            Label(
              loadFailed ? "Couldn't load connectors" : "No connectors",
              systemImage: loadFailed ? "exclamationmark.triangle" : "puzzlepiece.extension")
          } description: {
            Text(
              loadFailed
                ? loadError
                  ?? String(
                    localized: "Is your server still reachable?",
                    comment: "Shown under Couldn't load connectors when the server gave no reason.")
                : String(
                  localized: "This server offers no connectors yet.",
                  comment: "Shown when the server answered with an empty connector list."))
          } actions: {
            if loadFailed {
              Button("Retry") { Task { await load() } }
                .accessibilityIdentifier("connectors-retry")
            }
          }
        } else {
          List {
            if loadFailed {
              Section {
                Label {
                  Text(
                    loadError
                      ?? String(
                        localized:
                          "Whelk could not load this server's connectors. Is it still reachable?",
                        comment:
                          "Shown above the connector list when the catalog could not be read.")
                  )
                  .foregroundStyle(WhelkColor.foreground)
                } icon: {
                  Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(WhelkColor.caution)
                }
                .accessibilityIdentifier("connector-catalog-failed")
              }
            }
            if readOnly {
              Section {
                Text(
                  "This conversation has no workspace, so these are what the server offers. Add a workspace, and you can turn on each one for it."
                )
                .foregroundStyle(WhelkColor.foreground)
              }
            }
            if let notice = appEnvironment.connectorNotice {
              Section {
                ManagedPolicyNotice(notice)
              }
            }
            if !connectors.isEmpty {
              Section {
                ForEach(connectors) { connector in
                  ConnectorRow(
                    connector: connector,
                    isOn: binding(for: connector),
                    askedForByPreset: presetLeftOff.contains(connector.id),
                    readOnly: readOnly,
                    openDetail: { detailConnector = connector }
                  )
                }
              } header: {
                if readOnly {
                  Text("Connectors").ledgerSectionLabel()
                } else {
                  ledgerSectionHeader(
                    "Connectors",
                    help:
                      "You turn connectors on per conversation. A badged connector reaches an external service. Its calls are marked in the transcript. Changes apply on the next turn."
                  )
                }
              } footer: {
                if !readOnly, !presetNotOffered.isEmpty {
                  Text(
                    "This conversation's preset also asked for \(presetNotOffered.joined(separator: ", ")), which this server does not offer."
                  )
                }
              }
            }
            mcpSection
            broughtSection
            pluginsSection
          }
        }
      }
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .navigationTitle("Connectors")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .alert(
        "Couldn't change that connector",
        isPresented: Binding(get: { toggleError != nil }, set: { if !$0 { toggleError = nil } })
      ) {
        Button("OK", role: .cancel) {}
      } message: {
        Text(toggleError ?? "")
      }
      .ledgerSheet(item: $detailConnector) { connector in
        ConnectorDetailView(
          connector: connector,
          askedForByPreset: presetLeftOff.contains(connector.id),
          readOnly: readOnly,
          signIn: { await signIn(to: connector.id) },
          setAccess: { await setAccess(of: connector.id, to: $0) }
        )
      }
      .task {
        guard !loaded else { return }
        await load()
      }
    }
  }

  private func load() async {
    loaded = true
    loadFailed = false
    loadError = nil
    let armed =
      (try? appEnvironment.conversations.conversation(id: conversationID))?.agentSessionId
      != nil
    readOnly = !armed
    do {
      connectors =
        armed
        ? try await appEnvironment.fetchAgentConnectors(for: conversationID)
        : try await appEnvironment.fetchServerCatalog(for: conversationID)
      if !readOnly { readPresetIntent() }
    } catch {
      loadFailed = true
      loadError = (error as? AdapterError)?.userMessage
    }
    mcpServers =
      (try? await appEnvironment.fetchAgentMcpServers(for: conversationID)) ?? []
    if armed {
      brought =
        (try? await appEnvironment.fetchBroughtConnectors(for: conversationID))
        ?? WhelkHubAdapter.BroughtConnectors(gatewayEnabled: false, brought: [])
    }
  }

  private func readPresetIntent() {
    guard let record = try? appEnvironment.conversations.conversation(id: conversationID) else {
      return
    }
    let wanted = record.presetConnectorIDs
    guard !wanted.isEmpty else { return }
    let catalog = connectors.map {
      PresetConnectorCandidate(id: $0.id, badged: $0.badged, enabled: $0.enabled)
    }
    presetLeftOff = Set(presetConnectorsLeftOff(wanted: wanted, catalog: catalog))
    presetNotOffered = presetConnectorsNotOffered(wanted: wanted, catalog: catalog)
  }

  @ViewBuilder private var mcpSection: some View {
    if !mcpServers.isEmpty {
      Section {
        ForEach(mcpServers) { server in
          VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 8) {
              Text(server.name).ledgerData(15)
              Spacer(minLength: 8)
              Text(
                server.healthy
                  ? String(
                    localized: "On", comment: "An MCP server that is reachable in a session.")
                  : String(
                    localized: "Off", comment: "An MCP server that is not reachable in a session.")
              )
              .font(WhelkFont.text(.caption))
              .foregroundStyle(WhelkColor.secondary)
            }
            if let problem = server.problem {
              Text(problem)
                .font(WhelkFont.text(.caption))
                .foregroundStyle(WhelkColor.foreground)
            }
          }
          .accessibilityElement(children: .combine)
          .accessibilityIdentifier("mcp-server-\(server.name)")
        }
      } header: {
        Text("MCP servers").ledgerSectionLabel()
      } footer: {
        Text(
          "These serve this session its MCP tools. A tool call asks before it runs, unless the server marks the tool a free read."
        )
        .foregroundStyle(WhelkColor.foreground)
      }
    }
  }

  @ViewBuilder private var broughtSection: some View {
    if brought.brought.contains(where: { $0.tier == nil }) {
      Section {
        ForEach(Array(brought.brought.enumerated()), id: \.offset) { index, server in
          if server.tier == nil {
            BroughtConnectorRow(server: server, index: index)
          }
        }
      } header: {
        Text("Brought to this server").ledgerSectionLabel()
      } footer: {
        VStack(alignment: .leading, spacing: 6) {
          Text(
            "An operator added these to the server. They reach an agent through this server's MCP gateway, so they cannot be turned on for this conversation. Whelk did not review them."
          )
          if !brought.gatewayEnabled {
            Label(
              "This server's MCP gateway is off, so nothing reaches them yet.",
              systemImage: "exclamationmark.triangle"
            )
            .foregroundStyle(WhelkColor.caution)
          }
        }
      }
    }
  }

  @ViewBuilder private var pluginsSection: some View {
    if brought.brought.contains(where: { $0.tier != nil }) {
      Section {
        ForEach(Array(brought.brought.enumerated()), id: \.offset) { index, server in
          if server.tier != nil {
            BroughtConnectorRow(server: server, index: index)
          }
        }
      } header: {
        Text("Installed plugins").ledgerSectionLabel()
      } footer: {
        Text(
          "An operator installed these on the server. Each reaches its own service when a conversation uses it. Its tier says who signed it."
        )
      }
    }
  }

  private func signIn(to connector: String) async {
    do {
      guard
        let url = try await appEnvironment.connectorAuthURL(
          for: conversationID, connector: connector)
      else {
        toggleError = String(
          localized:
            "This conversation is not on a Whelk Server, so there is nothing to sign in to.",
          comment: "Shown when a sign-in is asked for on a conversation with no server.")
        return
      }
      #if canImport(UIKit)
        await UIApplication.shared.open(url)
      #elseif canImport(AppKit)
        NSWorkspace.shared.open(url)
      #endif
    } catch {
      toggleError =
        (error as? AdapterError)?.userMessage
        ?? String(
          localized: "The server could not be asked where to sign in. Is it still reachable?",
          comment: "Shown when asking the server for a connector sign-in address fails.")
    }
  }

  private func setAccess(of connector: String, to access: String) async {
    do {
      guard
        try await appEnvironment.setConnectorAccess(
          for: conversationID, connector: connector, access: access)
      else {
        toggleError = String(
          localized:
            "This conversation is not on a Whelk Server, so there is nothing to sign in to.",
          comment: "Shown when a sign-in is asked for on a conversation with no server.")
        return
      }
      if let index = connectors.firstIndex(where: { $0.id == connector }) {
        connectors[index].access = access
      }
    } catch {
      toggleError =
        (error as? AdapterError)?.userMessage
        ?? String(
          localized: "The server couldn't save the access. Is it still reachable?",
          comment: "Shown when changing a connector's read or write access failed with no reason.")
    }
  }

  private func binding(for connector: WhelkHubAdapter.ConnectorInfo) -> Binding<Bool> {
    Binding(
      get: { connectors.first { $0.id == connector.id }?.enabled ?? connector.enabled },
      set: { newValue in setEnabled(connector.id, newValue) }
    )
  }

  private func setEnabled(_ id: String, _ enabled: Bool) {
    setLocal(id, enabled)
    Task {
      do {
        try await appEnvironment.setAgentConnector(for: conversationID, id: id, enabled: enabled)
      } catch {
        setLocal(id, !enabled)
        toggleError =
          (error as? AdapterError)?.userMessage
          ?? (enabled
            ? String(
              localized: "The server couldn't enable it. Is it still reachable?",
              comment: "Shown when turning a connector on failed with no reason from the server.")
            : String(
              localized: "The server couldn't disable it. Is it still reachable?",
              comment: "Shown when turning a connector off failed with no reason from the server."))
      }
    }
  }

  private func setLocal(_ id: String, _ enabled: Bool) {
    guard let index = connectors.firstIndex(where: { $0.id == id }) else { return }
    connectors[index].enabled = enabled
    readPresetIntent()
  }
}

private struct BroughtConnectorRow: View {
  let server: WhelkHubAdapter.BroughtConnector
  let index: Int

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 8) {
        Text(server.id).ledgerData(15)
        Spacer(minLength: 8)
        if let tier = server.tier, let label = connectorTierLabel(tier) {
          pill(label)
        } else if !server.verified {
          pill(String(localized: "Unverified"))
        }
      }
      PluginBoundaryBadge(boundary: server.boundary)
      reach
      refusal
    }
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("brought-connector-\(index)")
  }

  @ViewBuilder private var refusal: some View {
    if let why = server.refusal {
      Label {
        Text(why).foregroundStyle(WhelkColor.foreground)
      } icon: {
        Image(systemName: "exclamationmark.triangle.fill")
          .foregroundStyle(WhelkColor.caution)
      }
      .font(WhelkFont.ui(12))
    }
  }

  @ViewBuilder private var reach: some View {
    switch server.transport {
    case "remote":
      if let host = server.reaches {
        VStack(alignment: .leading, spacing: 2) {
          Text("Reaches this host, and no other:")
            .font(WhelkFont.ui(12))
            .foregroundStyle(WhelkColor.secondary)
          Text(host).ledgerData()
        }
      } else {
        Label {
          Text("Whelk could not read this address well enough to name a host.")
            .foregroundStyle(WhelkColor.foreground)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
            .foregroundStyle(WhelkColor.caution)
        }
        .font(WhelkFont.ui(12))
      }
    case "stdio":
      VStack(alignment: .leading, spacing: 2) {
        if let program = server.program {
          HStack(spacing: 4) {
            Text("Runs on the server:")
              .font(WhelkFont.ui(12))
              .foregroundStyle(WhelkColor.secondary)
            Text(program).ledgerData()
          }
        }
        Label {
          Text("Whelk does not bound where this one connects.")
            .foregroundStyle(WhelkColor.foreground)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
            .foregroundStyle(WhelkColor.caution)
        }
        .font(WhelkFont.ui(12))
      }
    default:
      Text("This server reports a kind this version of Whelk does not know.")
        .font(WhelkFont.ui(12))
        .foregroundStyle(WhelkColor.foreground)
    }
  }

  private func pill(_ text: String) -> some View {
    Text(text)
      .font(WhelkFont.data(10))
      .textCase(.uppercase)
      .tracking(1.4)
      .foregroundStyle(WhelkColor.sealText)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(WhelkColor.seal, in: Capsule())
  }

}

struct ConnectorReach: Equatable {
  let label: String
  let sentence: String
}

func connectorReach(_ wire: WhelkHubAdapter.ConnectorEgressWire?) -> ConnectorReach? {
  guard let wire else { return nil }
  let egress = connectorEgressFromWire(policy: wire.policy, hosts: wire.hosts)
  switch egress {
  case .declared:
    let hosts = connectorEgressHosts(egress: egress)
    return ConnectorReach(
      label: String(
        localized: "Reaches \(hosts)",
        comment: "What a connector may reach. The placeholder is a list of host names."),
      sentence: String(
        localized: "Whelk Server refuses any other host.",
        comment: "Under a connector that names the hosts it may reach."))
  case .configured:
    return ConnectorReach(
      label: String(
        localized: "Reaches the endpoint set on your server",
        comment: "What a connector may reach: one address the server's operator configured."),
      sentence: String(
        localized: "The server's operator sets the address, and a model cannot change it.",
        comment: "Under a connector that reaches a configured endpoint."))
  case .callerNamed:
    return ConnectorReach(
      label: String(
        localized: "Reaches the host each call names",
        comment: "What a connector may reach: the host a tool call names, such as web fetch."),
      sentence: String(
        localized:
          "Each call runs inside the permission you give, and Whelk Server refuses a private address.",
        comment: "Under a connector that reaches the host each call names."))
  case .noHost:
    return ConnectorReach(
      label: String(
        localized: "Opens no connection itself",
        comment: "What a connector may reach: Whelk opens no connection for it."),
      sentence: String(
        localized:
          "Whelk opens no network connection for it, and a connector that runs as its own program makes its own calls.",
        comment: "Under a connector for which Whelk opens no connection."))
  case .unknown:
    return nil
  }
}

private struct ConnectorRow: View {
  let connector: WhelkHubAdapter.ConnectorInfo
  @Binding var isOn: Bool
  let askedForByPreset: Bool
  var readOnly: Bool = false
  let openDetail: () -> Void

  var body: some View {
    HStack(spacing: 10) {
      label
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityIdentifier("connector-row-\(connector.id)")
      Button(action: openDetail) {
        Image(systemName: "info.circle")
          .foregroundStyle(WhelkColor.accent)
      }
      .buttonStyle(.plain)
      .accessibilityLabel("More information")
      .accessibilityIdentifier("connector-details-\(connector.id)")
      if !readOnly {
        Toggle("", isOn: $isOn)
          .labelsHidden()
          .accessibilityLabel(connector.displayName)
          .accessibilityIdentifier("connector-toggle-\(connector.id)")
      }
    }
  }

  @ViewBuilder private var label: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(connector.displayName)
      if connector.badged {
        Label("Leaves your network", systemImage: "cloud")
          .font(WhelkFont.text(.caption))
          .foregroundStyle(WhelkColor.caution)
      }
      if let reach = connectorReach(connector.egress) {
        Text(verbatim: reach.label)
          .font(WhelkFont.text(.caption))
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityIdentifier("connector-reach-\(connector.id)")
      }
      if askedForByPreset {
        Text(
          connector.badged
            ? "This conversation's preset asked for this. It reaches an external service, so it was left off for you to turn on."
            : "This conversation's preset asked for this, and turning it on did not take. Turn it on here."
        )
        .font(WhelkFont.text(.caption))
        .foregroundStyle(WhelkColor.foreground)
        .accessibilityIdentifier("connector-preset-left-off-\(connector.id)")
      }
    }
  }
}

private struct ConnectorDetailView: View {
  @Environment(\.dismiss) private var dismiss
  let connector: WhelkHubAdapter.ConnectorInfo
  let askedForByPreset: Bool
  var readOnly: Bool = false
  let signIn: () async -> Void
  let setAccess: (String) async -> Void

  var body: some View {
    NavigationStack {
      Form {
        if connector.badged {
          Section {
            Label("Leaves your network", systemImage: "cloud")
              .font(WhelkFont.text(.callout))
              .foregroundStyle(WhelkColor.caution)
          }
        }
        if let reach = connectorReach(connector.egress) {
          Section {
            Text(verbatim: reach.label)
              .foregroundStyle(WhelkColor.foreground)
              .accessibilityIdentifier("connector-detail-reach-\(connector.id)")
            Text(verbatim: reach.sentence)
              .font(WhelkFont.text(.callout))
              .foregroundStyle(WhelkColor.secondary)
          }
        }
        Section {
          Text(ConnectorDetailView.authSentence(connector.auth))
            .foregroundStyle(WhelkColor.foreground)
          if !readOnly, connector.auth == "needs_auth" || connector.auth == "error" {
            Button("Sign in on the server") { Task { await signIn() } }
              .foregroundStyle(WhelkColor.accent)
              .accessibilityIdentifier("connector-sign-in-\(connector.id)")
          }
        }
        if let access = connector.access {
          Section {
            Picker(
              "Access",
              selection: Binding(
                get: { access }, set: { chosen in Task { await setAccess(chosen) } })
            ) {
              Text("Read only").tag("read")
              Text("Read and write").tag("write")
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("connector-access-\(connector.id)")
          } header: {
            Text("Access").ledgerSectionLabel()
          } footer: {
            Text(
              "With Read only, Whelk Server hides each write tool and refuses each write call. The token from the service can still write."
            )
          }
        }
        if askedForByPreset {
          Section {
            Text(
              connector.badged
                ? "This conversation's preset asked for this. It reaches an external service, so it was left off for you to turn on."
                : "This conversation's preset asked for this, and turning it on did not take. Turn it on here."
            )
            .foregroundStyle(WhelkColor.foreground)
          }
        }
      }
      .formStyle(.grouped)
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .navigationTitle(connector.displayName)
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
    }
  }

  static func authSentence(_ auth: String) -> String {
    switch auth {
    case "not_required":
      return String(
        localized: "Ready. It signs in to nothing.",
        comment: "A connector that needs no sign-in.")
    case "connected":
      return String(localized: "Connected.", comment: "A connector that is signed in.")
    case "needs_auth":
      return String(
        localized: "Sign in to it on the server before using it.",
        comment: "A connector whose sign-in has not been done.")
    case "needs_setup":
      return String(
        localized:
          "The server has no client id for it yet, so whoever runs the server has to register it.",
        comment: "A connector the server has no credentials registered for.")
    case "error":
      return String(
        localized: "The server could not read its credentials. Sign in to it again on the server.",
        comment: "A connector whose stored credentials could not be read.")
    default:
      return String(
        localized: "The server reports its state as \"\(auth)\", which this build does not know.",
        comment: "A connector state this build of the app does not recognize.")
    }
  }
}
