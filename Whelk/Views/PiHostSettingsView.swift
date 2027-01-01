import SwiftUI
import WhelkKit
import WhelkSSH

struct PiHostSettingsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @AppStorage(SettingsKeys.piHostURL) private var piHostURL = ""
  @AppStorage(SettingsKeys.piWorkspace) private var piWorkspace = ""

  @State private var host = ""
  @State private var port = "22"
  @State private var username = ""
  @State private var workspace = ""
  @State private var privateKeyText = ""
  @State private var passphrase = ""
  @State private var hasStoredKey = false
  @State private var saveError: String?
  #if os(macOS)
    @State private var discoveredKeys: [URL] = []
  #endif

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField("Host", text: $host, prompt: Text("raspberrypi.local"))
            .noAutocapitalization()
            .autocorrectionDisabled()
            .urlKeyboard()
            .accessibilityIdentifier("pi-host-field")
          TextField("Port", text: $port, prompt: Text("22"))
            .numberPadKeyboard()
            .accessibilityIdentifier("pi-port-field")
          TextField("Username", text: $username, prompt: Text("pi"))
            .noAutocapitalization()
            .autocorrectionDisabled()
            .accessibilityIdentifier("pi-username-field")
          TextField("Workspace", text: $workspace, prompt: Text("/home/pi/project"))
            .noAutocapitalization()
            .autocorrectionDisabled()
            .accessibilityIdentifier("pi-workspace-field")
        } header: {
          Text("Host")
        } footer: {
          Text("pi runs over SSH: Whelk `cd`s into the workspace, then execs `pi --mode rpc`.")
        }

        #if os(macOS)
          if !discoveredKeys.isEmpty {
            Section {
              ForEach(discoveredKeys, id: \.path) { url in
                Button(url.lastPathComponent) {
                  privateKeyText = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
                }
              }
            } header: {
              Text("Found in ~/.ssh")
            } footer: {
              Text("Unencrypted SSH keys found on this Mac. Pick one to load it below.")
            }
          }
        #endif

        Section {
          TextEditor(text: $privateKeyText)
            .font(WhelkFont.mono(.footnote))
            .frame(minHeight: 160)
            .accessibilityLabel("SSH private key")
            .accessibilityIdentifier("pi-key-field")
          SecureField("Passphrase (if the key is encrypted)", text: $passphrase)
            .accessibilityIdentifier("pi-passphrase-field")
        } header: {
          Text("Private Key")
        } footer: {
          Text(
            hasStoredKey && privateKeyText.isEmpty
              ? "A key is already stored for this host. Paste a new one to replace it."
              : "Paste the contents of a `-----BEGIN OPENSSH PRIVATE KEY-----` file (ed25519 or ECDSA). Add its passphrase above if it's encrypted."
          )
        }

        if let saveError {
          Section {
            Text(saveError)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.danger)
              .accessibilityIdentifier("pi-host-error")
          }
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 460, idealWidth: 520, minHeight: 460)
      #endif
      .navigationTitle("pi Host (SSH)")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save", action: save)
            .disabled(
              host.trimmingCharacters(in: .whitespaces).isEmpty
                || username.trimmingCharacters(in: .whitespaces).isEmpty
            )
            .accessibilityIdentifier("pi-host-save-button")
        }
      }
      .onAppear(perform: populate)
    }
  }

  private func saveRosterRow(for connection: PiConnection) {
    guard let url = URL(string: connection.urlString) else { return }
    let trimmedWorkspace = (try? workspacePath(raw: workspace)) ?? nil
    let existing = (try? appEnvironment.servers.servers())?.first { $0.kind == .pi }
    var config =
      existing
      ?? ServerConfig(
        name: ServerKind.pi.displayName, baseURL: url, kind: .pi
      )
    config.baseURL = url
    config.workspace = trimmedWorkspace.isEmpty ? nil : trimmedWorkspace
    try? appEnvironment.servers.save(config)
  }

  private func populate() {
    if let connection = PiConnection(urlString: piHostURL) {
      host = connection.host
      port = String(connection.port)
      username = connection.username
      hasStoredKey = (try? PiHostSecret().privateKeyPEM(for: connection))?.isEmpty == false
    }
    workspace = piWorkspace
    #if os(macOS)
      discoveredKeys = Self.scanSSHDirectory()
    #endif
  }

  private func save() {
    saveError = nil
    let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
    let trimmedUsername = username.trimmingCharacters(in: .whitespacesAndNewlines)
    let resolvedPort =
      Int(port.trimmingCharacters(in: .whitespacesAndNewlines)) ?? PiConnection.defaultPort
    guard !trimmedHost.isEmpty, !trimmedUsername.isEmpty else {
      saveError = String(
        localized: "Host and username are required.",
        comment: "Shown when the pi host form is saved without a host or a user name.")
      return
    }
    let connection = PiConnection(username: trimmedUsername, host: trimmedHost, port: resolvedPort)
    do {
      _ = try workspacePath(raw: workspace)
    } catch {
      saveError = String(
        localized: "The workspace must be an absolute path, or start with ~.",
        comment: "Shown when the typed workspace path is relative.")
      return
    }

    let trimmedKey = privateKeyText.trimmingCharacters(in: .whitespacesAndNewlines)
    let enteredPassphrase = passphrase.isEmpty ? nil : passphrase
    if !trimmedKey.isEmpty {
      do {
        _ = try OpenSSHPrivateKey.parsePrivateKey(
          pem: privateKeyText, passphrase: enteredPassphrase)
      } catch let error as OpenSSHPrivateKeyError {
        saveError = error.userMessage
        return
      } catch {
        saveError = String(
          localized: "Couldn't read this SSH private key. Check it's a valid OpenSSH file.",
          comment: "Shown when the pasted SSH key could not be parsed.")
        return
      }
    } else if !hasStoredKey {
      saveError = String(
        localized: "Paste this host's private key.",
        comment: "Shown when the pi host form is saved with no SSH key.")
      return
    }

    do {
      let secret = PiHostSecret()
      if let previous = PiConnection(urlString: piHostURL), previous != connection {
        if trimmedKey.isEmpty {
          try secret.setPrivateKeyPEM(secret.privateKeyPEM(for: previous), for: connection)
          try secret.setPassphrase(secret.passphrase(for: previous), for: connection)
        }
        try secret.setPrivateKeyPEM(nil, for: previous)
        try secret.setPassphrase(nil, for: previous)
        try secret.setHostKeyFingerprint(nil, for: previous)
      }
      if !trimmedKey.isEmpty {
        try secret.setPrivateKeyPEM(privateKeyText, for: connection)
        try secret.setPassphrase(enteredPassphrase, for: connection)
      }
      piHostURL = connection.urlString
      piWorkspace = workspace.trimmingCharacters(in: .whitespacesAndNewlines)
      saveRosterRow(for: connection)
      dismiss()
    } catch {
      saveError = String(
        localized: "Couldn't save to the Keychain. Try again.",
        comment: "Shown when the SSH key could not be written to the Keychain.")
    }
  }

  #if os(macOS)
    private static func scanSSHDirectory() -> [URL] {
      let sshDir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(
        ".ssh", isDirectory: true)
      guard
        let entries = try? FileManager.default.contentsOfDirectory(
          at: sshDir, includingPropertiesForKeys: nil)
      else {
        return []
      }
      return entries.filter { url in
        let name = url.lastPathComponent
        guard name.hasPrefix("id_"), !name.hasSuffix(".pub") else { return false }
        guard let contents = try? String(contentsOf: url, encoding: .utf8) else { return false }
        return (try? OpenSSHPrivateKey.parsePrivateKey(pem: contents, passphrase: nil)) != nil
      }
    }
  #endif
}
