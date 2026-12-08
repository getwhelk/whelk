import SwiftUI
import WhelkKit

struct AddServerFlowView: View {
  var initialCode: String = ""
  var initialSeat: SeatInvite? = nil

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var path: [Step] = []
  @State private var codeText = ""
  @State private var codeError: String?
  @State private var showScanner = false
  @State private var scanning = false
  @State private var scanned: [DiscoveredEndpoint] = []
  @State private var didScan = false
  @State private var pendingDiscovered: DiscoveredEndpoint?

  enum Step: Hashable {
    case address
    case addressKind(ServerTypeChoice)
    case roster(String)
    case seat(SeatJoinView.Target)
  }

  var body: some View {
    NavigationStack(path: $path) {
      Form {
        discoverSection
        codeSection
        addressSection
      }
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 460, idealWidth: 500, minHeight: 420)
      #endif
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      .navigationTitle("Add a server")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
      }
      .navigationDestination(for: Step.self) { step in
        switch step {
        case .address:
          AddServerView(
            initialDiscovered: pendingDiscovered, onFinish: { dismiss() }, embedded: true)
        case .addressKind(let choice):
          AddServerView(initialType: choice, onFinish: { dismiss() }, embedded: true)
        case .roster(let raw):
          RosterApplyView(rawCode: raw) { dismiss() }
        case .seat(let target):
          SeatJoinView(target: target) { dismiss() }
        }
      }
      .ledgerSheet(isPresented: $showScanner) {
        CodeScannerView { scanned in
          showScanner = false
          codeText = scanned
          continueFromCode()
        }
      }
      .onAppear(perform: start)
    }
  }

  // MARK: Discover

  private var discoverSection: some View {
    Section {
      if scanning {
        HStack {
          ProgressView()
          Text("Looking on your network…")
            .foregroundStyle(WhelkColor.foreground)
        }
      } else {
        Button(action: scanForServers) {
          Label("Look again", systemImage: "arrow.clockwise")
        }
        .accessibilityIdentifier("scan-servers-button")
      }

      ForEach(scanned, id: \.url) { endpoint in
        Button {
          pendingDiscovered = endpoint
          path.append(.address)
        } label: {
          VStack(alignment: .leading, spacing: 2) {
            Text(endpoint.name)
            Text(endpoint.url.absoluteString).ledgerData()
          }
        }
      }

      if didScan, scanned.isEmpty, !scanning {
        Text(
          "No server answered on this device's own ports. A server on another machine, including your Mac when you are on iPhone or iPad, needs its address below."
        )
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.foreground)
      }
    } header: {
      Text("On your network").ledgerSectionLabel()
    } footer: {
      Text(
        "Whelk looks on this device for a Whelk Server and for LM Studio, Ollama, mlx-lm, vLLM, llama.cpp and Open WebUI on their usual ports. A server on another machine needs its address."
      )
    }
  }

  // MARK: Code

  private var codeSection: some View {
    Section {
      Button(action: { showScanner = true }) {
        Label("Scan QR code", systemImage: "qrcode.viewfinder")
      }
      .accessibilityIdentifier("scan-qr-button")

      VStack(alignment: .leading, spacing: 6) {
        Text("Paste the pairing code or whelk:// link")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
          .frame(maxWidth: .infinity, alignment: .leading)
        TextField("", text: $codeText, axis: .vertical)
          .lineLimit(2...6)
          .monospaced()
          .multilineTextAlignment(.leading)
          .frame(maxWidth: .infinity, alignment: .leading)
          .urlKeyboard()
          .noAutocapitalization()
          .autocorrectionDisabled()
          .onChange(of: codeText) { codeError = nil }
          .accessibilityLabel("Pairing or invite code")
          .accessibilityIdentifier("pairing-blob-field")
      }

      Button(action: continueFromCode) {
        Label("Continue", systemImage: "arrow.right")
      }
      .disabled(codeText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
      .accessibilityIdentifier("pair-button")

      if let codeError {
        Label {
          Text(codeError)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
        }
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.caution)
        .accessibilityIdentifier("pairing-error")
      }
    } header: {
      Text("Have a code?").ledgerSectionLabel()
    } footer: {
      Text(
        "Scan the QR another paired device shows, or paste its pairing code or `whelk://` link. An invite to someone's server works here too. Whelk tries the server's addresses in order and connects to the first that answers."
      )
    }
  }

  // MARK: Address

  private var addressSection: some View {
    Section {
      Button {
        path.append(.addressKind(.agent(.whelkHub)))
      } label: {
        Label("Whelk Server", systemImage: "server.rack")
      }
      .accessibilityIdentifier("add-address-whelk")

      Button {
        path.append(.addressKind(.dialect(.lmStudio)))
      } label: {
        Label("A local runtime", systemImage: "cpu")
      }
      .accessibilityIdentifier("add-address-runtime")

      if appEnvironment.allowsServerKind(.anthropic) {
        Button {
          path.append(.addressKind(.anthropic))
        } label: {
          Label("A cloud provider", systemImage: "cloud")
        }
        .accessibilityIdentifier("add-address-cloud")
      }

      Button {
        path.append(.addressKind(.agent(.opencode)))
      } label: {
        Label("Another agent backend", systemImage: "terminal")
      }
      .accessibilityIdentifier("add-address-opencode")
    } header: {
      Text("By address").ledgerSectionLabel()
    } footer: {
      VStack(alignment: .leading, spacing: 4) {
        Text(
          "A Whelk Server, a local runtime you run, or a cloud provider you point Whelk at. Whelk Server is a choice, not a requirement."
        )
        if let notice = appEnvironment.cloudOffNotice {
          ManagedPolicyNotice(notice)
        }
      }
    }
  }

  // MARK: Actions

  private func start() {
    if let initialSeat {
      path = [.seat(.invite(initialSeat))]
      return
    }
    if !initialCode.isEmpty, codeText.isEmpty {
      codeText = initialCode
      continueFromCode()
      return
    }
    scanForServers()
  }

  private func scanForServers() {
    scanning = true
    didScan = false
    scanned = []
    Task {
      var found: [DiscoveredEndpoint] = []
      for await endpoint in LocalhostEndpointDiscovery().discover() {
        found.append(endpoint)
      }
      scanned = found.whelkServerFirst()
      scanning = false
      didScan = true
    }
  }

  private func continueFromCode() {
    let raw = codeText.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !raw.isEmpty else { return }
    // One front door: whelk-core folds the seat and pairing codes into one
    // decode, so a single field accepts either and never guesses.
    switch decodeConnectionCode(raw: raw) {
    case .seat(let invite):
      path.append(.seat(.invite(invite)))
    case .pairing:
      path.append(.roster(raw))
    case .unrecognized(let problem):
      let looksLikeLink = raw.lowercased().hasPrefix("whelk://")
      if !looksLikeLink, appEnvironment.whelkServer() != nil {
        path.append(.seat(.code(raw)))
        return
      }
      codeError = RosterApplyView.sentence(for: problem)
    }
  }
}
