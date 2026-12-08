import SwiftUI
import WhelkKit

struct PartnerGrantView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var partner = ""
  @State private var rateText = "0"
  @State private var expiresText = "24"
  @State private var renewable = false
  @State private var models: [SeatClient.ServedModel] = []
  @State private var picked: Set<String> = []
  @State private var loadingModels = true
  @State private var minting = false
  @State private var grant: String?
  @State private var failure: String?
  @State private var renewableGrants: [SeatClient.RenewableGrant] = []
  @State private var grantsFailure: String?
  @State private var revoking: SeatClient.RenewableGrant?

  private var canMint: Bool {
    !partner.trimmingCharacters(in: .whitespaces).isEmpty && !picked.isEmpty && !minting
  }

  var body: some View {
    NavigationStack {
      Form {
        if appEnvironment.whelkServer() == nil {
          Section {
            Text("Add your Whelk Server first. A partner grant is minted on the server you run.")
              .foregroundStyle(WhelkColor.foreground)
            Button("Open Settings") {
              appEnvironment.open(.settings(section: .server))
              dismiss()
            }
            .accessibilityIdentifier("empty-open-settings")
          }
        } else if let grant {
          grantSection(grant)
          renewableSection
        } else {
          formSection
          if let failure {
            Section {
              Label {
                Text(failure)
              } icon: {
                Image(systemName: "exclamationmark.triangle.fill")
              }
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.danger)
              .accessibilityIdentifier("partner-grant-error")
            }
          }
          renewableSection
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 460, idealWidth: 520, minHeight: 420)
      #endif
      .navigationTitle("Approve a partner")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .task {
        await loadModels()
        await loadRenewableGrants()
      }
      .confirmationDialog(
        "Revoke the grant for \(revoking?.partner ?? "")?",
        isPresented: Binding(get: { revoking != nil }, set: { if !$0 { revoking = nil } }),
        titleVisibility: .visible
      ) {
        Button("Revoke", role: .destructive) {
          if let grant = revoking { Task { await revoke(grant) } }
        }
        Button("Cancel", role: .cancel) {}
      } message: {
        Text("The partner app loses access at once and cannot renew. This cannot be undone.")
      }
    }
  }

  private var formSection: some View {
    Group {
      Section("Partner") {
        TextField("The partner app's name", text: $partner)
          .foregroundStyle(WhelkColor.foreground)
      }
      Section("Limits") {
        TextField("Calls a minute (0 for no limit)", text: $rateText)
          .foregroundStyle(WhelkColor.foreground)
        TextField("Expires in hours", text: $expiresText)
          .foregroundStyle(WhelkColor.foreground)
      }
      Section {
        Toggle(isOn: $renewable) {
          Text("Renewable").foregroundStyle(WhelkColor.foreground)
        }
        .accessibilityIdentifier("partner-grant-renewable")
      } footer: {
        Text(
          "The partner app can renew this grant before it expires, so it lasts until you revoke it."
        )
        .foregroundStyle(WhelkColor.foreground)
      }
      Section("Models the partner may call") {
        if loadingModels {
          Text("Reading the server's models\u{2026}").foregroundStyle(WhelkColor.foreground)
        } else if models.isEmpty {
          Text("The server serves no models.").foregroundStyle(WhelkColor.foreground)
        } else {
          ForEach(models, id: \.id) { model in
            Toggle(
              isOn: Binding(
                get: { picked.contains(model.id) },
                set: { on in
                  if on { picked.insert(model.id) } else { picked.remove(model.id) }
                }
              )
            ) {
              HStack(spacing: 8) {
                Text(model.id).foregroundStyle(WhelkColor.foreground)
                if model.cloud { CloudPill() }
              }
            }
          }
        }
      }
      Section {
        Button(minting ? "Minting\u{2026}" : "Mint the grant") {
          Task { await mint() }
        }
        .disabled(!canMint)
      }
    }
  }

  private func grantSection(_ grant: String) -> some View {
    Section {
      Text("The partner app scans this once to run inference on your server.")
        .foregroundStyle(WhelkColor.foreground)
      PartnerQRCode(text: grant)
        .frame(width: 240, height: 240)
        .frame(maxWidth: .infinity)
      Text(grant)
        .font(WhelkFont.mono(.caption))
        .foregroundStyle(WhelkColor.secondary)
        .textSelection(.enabled)
      Group {
        if renewable {
          Text(
            "The partner app can renew this grant, so it lasts until you revoke it. Revoke it under Renewable grants below."
          )
        } else {
          Text(
            "A grant cannot be recalled before it expires."
          )
        }
      }
      .font(WhelkFont.text(.footnote))
      .foregroundStyle(WhelkColor.foreground)
    }
  }

  private var renewableSection: some View {
    Section("Renewable grants") {
      if renewableGrants.isEmpty {
        Text("No renewable grant is live on this server.")
          .foregroundStyle(WhelkColor.foreground)
      }
      ForEach(renewableGrants) { grant in
        HStack {
          VStack(alignment: .leading, spacing: 2) {
            Text(grant.partner).foregroundStyle(WhelkColor.foreground)
            Text(grant.allowedModels.joined(separator: ", "))
              .font(WhelkFont.data(11))
              .foregroundStyle(WhelkColor.secondary)
          }
          Spacer()
          Button("Revoke", role: .destructive) { revoking = grant }
            .accessibilityIdentifier("partner-grant-revoke-\(grant.id)")
        }
      }
      if let grantsFailure {
        Text(grantsFailure)
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.danger)
      }
    }
  }

  private func loadRenewableGrants() async {
    guard let server = appEnvironment.whelkServer() else { return }
    do {
      renewableGrants = try await SeatClient.renewablePartnerGrants(
        baseURL: server.url, token: server.token)
      grantsFailure = nil
    } catch {
      grantsFailure = String(
        localized: "The renewable grants could not be read.",
        comment: "Shown when the partner screen cannot read the server's renewable grants.")
    }
  }

  private func revoke(_ grant: SeatClient.RenewableGrant) async {
    guard let server = appEnvironment.whelkServer() else { return }
    revoking = nil
    do {
      try await SeatClient.revokePartnerGrant(
        baseURL: server.url, id: grant.id, token: server.token)
      await loadRenewableGrants()
    } catch let error as AdapterError {
      grantsFailure = error.userMessage
    } catch {
      grantsFailure = String(
        localized: "The revoke did not finish. Try again.",
        comment: "Last-resort failure copy when revoking a renewable partner grant fails.")
    }
  }

  private func loadModels() async {
    guard let server = appEnvironment.whelkServer() else {
      loadingModels = false
      return
    }
    do {
      models = try await SeatClient.servedModels(baseURL: server.url, token: server.token)
    } catch {
      failure = String(
        localized: "The model list could not be read.",
        comment: "Shown when a partner grant form cannot read the server's model list.")
    }
    loadingModels = false
  }

  private func mint() async {
    guard let server = appEnvironment.whelkServer() else { return }
    guard let rate = Int(rateText.trimmingCharacters(in: .whitespaces)), rate >= 0 else {
      failure = String(
        localized: "The rate is a whole number of calls a minute, or 0.",
        comment: "Shown when the partner grant rate field is not a valid whole number.")
      return
    }
    guard let hours = Int(expiresText.trimmingCharacters(in: .whitespaces)), hours >= 1 else {
      failure = String(
        localized: "The expiry is a whole number of hours, at least 1.",
        comment: "Shown when the partner grant expiry field is not a valid whole number.")
      return
    }
    guard hours <= 720 else {
      failure = String(
        localized: "A grant lasts 720 hours (30 days) at most.",
        comment: "Shown when the partner grant expiry exceeds the server's 30-day ceiling.")
      return
    }
    failure = nil
    minting = true
    defer { minting = false }
    do {
      grant = try await SeatClient.mintPartnerGrant(
        baseURL: server.url,
        partner: partner.trimmingCharacters(in: .whitespaces),
        allowedModels: models.filter { picked.contains($0.id) }.map(\.id),
        ratePerMin: rate,
        expiresSeconds: hours * 3600,
        renewable: renewable,
        token: server.token
      )
      if renewable { await loadRenewableGrants() }
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = String(
        localized: "The mint did not finish. Try again.",
        comment:
          "Last-resort failure copy when minting a partner grant fails without a clear reason.")
    }
  }

}

private struct CloudPill: View {
  var body: some View {
    Text("Cloud")
      .font(WhelkFont.data(10))
      .textCase(.uppercase)
      .tracking(1.4)
      .foregroundStyle(WhelkColor.sealText)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(WhelkColor.seal, in: Capsule())
  }
}

struct PartnerQRCode: View {
  let text: String

  var body: some View {
    if let code = qrModules(text: text) {
      let modules = Int(code.width)
      let quiet = 4
      let side = CGFloat(modules + quiet * 2)
      Canvas { context, size in
        let scale = min(size.width, size.height) / side
        context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.white))
        for y in 0..<modules {
          for x in 0..<modules where code.dark[y * modules + x] {
            let rect = CGRect(
              x: CGFloat(x + quiet) * scale, y: CGFloat(y + quiet) * scale,
              width: scale, height: scale)
            context.fill(Path(rect), with: .color(.black))
          }
        }
      }
    }
  }
}
