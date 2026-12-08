import SwiftUI
import WhelkKit

struct PluginStoreView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var plugins: [WhelkHubAdapter.PluginCatalogEntry] = []
  @State private var loaded = false
  @State private var loadFailed = false
  @State private var loadError: String?
  @State private var actionError: String?
  @State private var busy: Set<String> = []
  @State private var detailPlugin: WhelkHubAdapter.PluginCatalogEntry?

  var body: some View {
    NavigationStack {
      Group {
        if appEnvironment.whelkServer() == nil {
          noServer
        } else if plugins.isEmpty {
          empty
        } else {
          catalogList
        }
      }
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .navigationTitle("Plugin store")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .alert(
        "Couldn't change that plugin",
        isPresented: Binding(get: { actionError != nil }, set: { if !$0 { actionError = nil } })
      ) {
        Button("OK", role: .cancel) {}
      } message: {
        Text(actionError ?? "")
      }
      .ledgerSheet(item: $detailPlugin) { plugin in
        PluginDetailView(
          plugin: current(plugin),
          busy: busy.contains(plugin.id),
          install: { await install(plugin.id) },
          remove: { await remove(plugin.id) }
        )
      }
      .task {
        guard !loaded else { return }
        await load()
      }
    }
  }

  @ViewBuilder private var noServer: some View {
    ContentUnavailableView {
      Label("No Whelk Server", systemImage: "server.rack")
    } description: {
      Text("Add your Whelk Server first. The store reads the plugins the server offers.")
    } actions: {
      Button("Open Settings") {
        appEnvironment.open(.settings(section: .server))
        dismiss()
      }
      .accessibilityIdentifier("plugin-store-open-settings")
    }
  }

  @ViewBuilder private var empty: some View {
    ContentUnavailableView {
      Label(
        loadFailed ? "Couldn't load plugins" : "No plugins",
        systemImage: loadFailed ? "exclamationmark.triangle" : "puzzlepiece.extension")
    } description: {
      Text(
        loadFailed
          ? loadError
            ?? String(
              localized: "Is your server still reachable?",
              comment: "Shown under Couldn't load plugins when the server gave no reason.")
          : String(
            localized: "This server offers no plugins yet.",
            comment: "Shown when the plugin store answered with an empty list."))
    } actions: {
      if loadFailed {
        Button("Retry") { Task { await load() } }
          .accessibilityIdentifier("plugin-store-retry")
      }
    }
  }

  @ViewBuilder private var catalogList: some View {
    List {
      if loadFailed {
        Section {
          Label {
            Text(
              loadError
                ?? String(
                  localized: "Whelk could not load this server's plugins. Is it still reachable?",
                  comment: "Shown above the plugin list when the catalog could not be read.")
            )
            .foregroundStyle(WhelkColor.foreground)
          } icon: {
            Image(systemName: "exclamationmark.triangle.fill")
              .foregroundStyle(WhelkColor.caution)
          }
          .accessibilityIdentifier("plugin-catalog-failed")
        }
      }
      Section {
        ForEach(plugins) { plugin in
          PluginRow(plugin: plugin, openDetail: { detailPlugin = plugin })
        }
      } header: {
        ledgerSectionHeader(
          "Plugins",
          help:
            "An operator installs a plugin on the server. Each plugin reaches its own service when a conversation uses it. Its tier says who signed it."
        )
      }
    }
  }

  private func current(_ plugin: WhelkHubAdapter.PluginCatalogEntry)
    -> WhelkHubAdapter.PluginCatalogEntry
  {
    plugins.first { $0.id == plugin.id } ?? plugin
  }

  private func load() async {
    loaded = true
    loadFailed = false
    loadError = nil
    do {
      plugins = try await appEnvironment.pluginCatalog()
    } catch {
      loadFailed = true
      loadError = (error as? AdapterError)?.userMessage
    }
  }

  private func install(_ id: String) async {
    busy.insert(id)
    defer { busy.remove(id) }
    do {
      plugins = try await appEnvironment.installPlugin(id)
    } catch {
      actionError =
        (error as? AdapterError)?.userMessage
        ?? String(
          localized: "The server couldn't install it. Is it still reachable?",
          comment: "Shown when installing a plugin failed with no reason from the server.")
    }
  }

  private func remove(_ id: String) async {
    busy.insert(id)
    defer { busy.remove(id) }
    do {
      plugins = try await appEnvironment.uninstallPlugin(id)
    } catch {
      actionError =
        (error as? AdapterError)?.userMessage
        ?? String(
          localized: "The server couldn't remove it. Is it still reachable?",
          comment: "Shown when removing a plugin failed with no reason from the server.")
    }
  }
}

func pluginLicenseLabel(_ license: String?) -> String? {
  switch license {
  case "apache":
    return String(
      localized: "Apache 2.0", comment: "The Apache 2.0 license of a plugin.")
  case "bsl":
    return String(
      localized: "Business Source License", comment: "The BSL license of a plugin.")
  case "enterprise":
    return String(
      localized: "Enterprise", comment: "The closed commercial license of a plugin.")
  default:
    return nil
  }
}

private struct PluginRow: View {
  let plugin: WhelkHubAdapter.PluginCatalogEntry
  let openDetail: () -> Void

  var body: some View {
    Button(action: openDetail) {
      HStack(spacing: 10) {
        VStack(alignment: .leading, spacing: 4) {
          HStack(spacing: 8) {
            Text(plugin.name)
              .foregroundStyle(WhelkColor.foreground)
            if plugin.installed {
              installedPill
            }
          }
          Text(plugin.summary)
            .font(WhelkFont.text(.caption))
            .foregroundStyle(WhelkColor.secondary)
          PluginBoundaryBadge(boundary: plugin.boundary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        Image(systemName: "chevron.forward")
          .font(WhelkFont.ui(12))
          .foregroundStyle(WhelkColor.secondary)
      }
    }
    .buttonStyle(.plain)
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("plugin-row-\(plugin.id)")
  }

  private var installedPill: some View {
    Text("Installed")
      .font(WhelkFont.data(10))
      .textCase(.uppercase)
      .tracking(1.4)
      .foregroundStyle(WhelkColor.sealText)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(WhelkColor.seal, in: Capsule())
  }
}

private struct PluginDetailView: View {
  @Environment(\.dismiss) private var dismiss
  let plugin: WhelkHubAdapter.PluginCatalogEntry
  let busy: Bool
  let install: () async -> Void
  let remove: () async -> Void

  var body: some View {
    NavigationStack {
      Form {
        Section {
          Text(plugin.summary)
            .foregroundStyle(WhelkColor.foreground)
          if let description = plugin.description, description != plugin.summary {
            Text(description)
              .font(WhelkFont.text(.callout))
              .foregroundStyle(WhelkColor.secondary)
          }
          PluginBoundaryBadge(boundary: plugin.boundary)
        }

        Section {
          if let publisher = plugin.publisher {
            row(
              String(localized: "Publisher", comment: "Label for who publishes a plugin."),
              publisher)
          }
          if let tier = connectorTierLabel(plugin.tier) {
            row(
              String(localized: "Trust", comment: "Label for a plugin's signing tier."), tier)
          }
          if let license = pluginLicenseLabel(plugin.license) {
            row(
              String(localized: "License", comment: "Label for a plugin's license."), license)
          }
          if plugin.paid {
            Label {
              Text("This plugin needs Enterprise.")
                .foregroundStyle(WhelkColor.foreground)
            } icon: {
              Image(systemName: "lock")
                .foregroundStyle(WhelkColor.work)
            }
            .accessibilityIdentifier("plugin-needs-enterprise-\(plugin.id)")
          }
        } header: {
          Text("Publisher").ledgerSectionLabel()
        }

        reachSection

        Section {
          actionButton
        } footer: {
          if plugin.installed {
            Text("An operator installed this on the server. Remove it to stop serving it.")
          } else {
            Text("An operator installs this on the server. Each call still asks before it runs.")
          }
        }
      }
      .formStyle(.grouped)
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      #if os(macOS)
        .frame(minWidth: 480, idealWidth: 560, minHeight: 480)
      #endif
      .navigationTitle(plugin.name)
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
    }
  }

  @ViewBuilder private var reachSection: some View {
    Section {
      if let hosts = plugin.reaches, !hosts.isEmpty {
        VStack(alignment: .leading, spacing: 4) {
          Text("Reaches these hosts, and no other:")
            .font(WhelkFont.text(.callout))
            .foregroundStyle(WhelkColor.secondary)
          ForEach(hosts, id: \.self) { host in
            Text(host).ledgerData()
          }
        }
        .accessibilityIdentifier("plugin-reaches-\(plugin.id)")
      } else if plugin.boundary == "cloud" {
        Label {
          Text("This plugin leaves your network. Whelk does not bound where it connects.")
            .foregroundStyle(WhelkColor.foreground)
        } icon: {
          Image(systemName: "cloud")
            .foregroundStyle(WhelkColor.caution)
        }
      } else {
        Text("This plugin declares no external host.")
          .foregroundStyle(WhelkColor.foreground)
      }
    } header: {
      Text("Network").ledgerSectionLabel()
    }
  }

  @ViewBuilder private var actionButton: some View {
    if plugin.installed {
      Button(role: .destructive) {
        Task { await remove() }
      } label: {
        if busy {
          ProgressView()
        } else {
          Text("Remove")
        }
      }
      .disabled(busy)
      .accessibilityIdentifier("plugin-remove-\(plugin.id)")
    } else {
      Button {
        Task { await install() }
      } label: {
        if busy {
          ProgressView()
        } else {
          Text("Install")
        }
      }
      .disabled(busy || plugin.paid)
      .foregroundStyle(plugin.paid ? WhelkColor.secondary : WhelkColor.accent)
      .accessibilityIdentifier("plugin-install-\(plugin.id)")
    }
  }

  private func row(_ label: String, _ value: String) -> some View {
    HStack(spacing: 8) {
      Text(verbatim: label)
        .foregroundStyle(WhelkColor.secondary)
      Spacer(minLength: 8)
      Text(verbatim: value)
        .foregroundStyle(WhelkColor.foreground)
    }
  }
}
