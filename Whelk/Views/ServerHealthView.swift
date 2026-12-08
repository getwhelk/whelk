import SwiftUI
import WhelkKit

struct ServerHealthView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var health: ServerHealthState?
  @State private var report: ModelStoreReport?
  @State private var update: ServerUpdateStatus?
  @State private var served: [SeatClient.ServedModel] = []
  @State private var servedFailure: String?
  @State private var checking = false
  @State private var watching = false
  @State private var pullRepo = ""
  @State private var pullQuant = ""
  @State private var budgetText = ""
  @State private var notice: String?
  @State private var failure: String?
  @State private var deleting: PulledModel?

  private var isOperator: Bool { report != nil }

  var body: some View {
    NavigationStack {
      Form {
        if appEnvironment.whelkServer() == nil {
          Section {
            Text("Add your Whelk Server first. The health view reads the server you run.")
              .foregroundStyle(WhelkColor.foreground)
            Button("Open Settings") {
              appEnvironment.open(.settings(section: .server))
              dismiss()
            }
            .accessibilityIdentifier("empty-open-settings")
          }
        } else {
          healthSection
          if let report {
            operatorSections(report)
          } else {
            memberSection
          }
          if let failure {
            Section {
              Label {
                Text(failure)
              } icon: {
                Image(systemName: "exclamationmark.triangle.fill")
              }
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.danger)
              .accessibilityIdentifier("server-health-error")
            }
          }
          if let notice {
            Section {
              Text(notice)
                .foregroundStyle(WhelkColor.foreground)
                .accessibilityIdentifier("server-health-notice")
            }
          }
        }
      }
      .scrollContentBackground(.hidden)
      .background(WhelkColor.background)
      #if os(macOS)
        .formStyle(.grouped)
        .frame(minWidth: 480, idealWidth: 560, minHeight: 520)
      #endif
      .navigationTitle("Server health")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
        ToolbarItem(placement: .primaryAction) {
          Button("Check again") { Task { await refresh() } }
            .disabled(checking)
            .accessibilityIdentifier("server-health-check")
        }
      }
      .task { await refresh() }
      .confirmationDialog(
        "Delete \(deleting?.repo ?? "") from this server?",
        isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
        titleVisibility: .visible
      ) {
        Button("Delete", role: .destructive) {
          if let model = deleting { Task { await remove(model) } }
        }
        Button("Cancel", role: .cancel) {}
      } message: {
        Text("The files leave the disk of your server. Pull the model again to restore it.")
      }
    }
  }

  @ViewBuilder private var healthSection: some View {
    Section {
      switch health {
      case .none:
        HStack {
          ProgressView()
          Text("Checking your server\u{2026}").foregroundStyle(WhelkColor.foreground)
        }
      case .up(let status):
        upRows(status)
      case .reachableButUnreadable(let error):
        Text(
          "Your server answers, but its status could not be read. Check again in a moment."
        )
        .foregroundStyle(WhelkColor.foreground)
        Text(error.userMessage).font(WhelkFont.text(.footnote)).foregroundStyle(
          WhelkColor.secondary)
      case .down(let error):
        downRows(error)
      }
      updateLine
    } header: {
      Text("Server").ledgerSectionLabel()
    }
  }

  @ViewBuilder private var updateLine: some View {
    if let update, report != nil {
      if update.available {
        Text("An update is available: \(update.latest).")
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("server-health-update")
        Text(
          "Run whelk server update on the machine that runs Whelk Server. It restarts the server."
        )
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.secondary)
      }
      LabeledContent("Automatic updates") {
        Text(update.autoUpdate ? LocalizedStringKey("On") : LocalizedStringKey("Off"))
          .foregroundStyle(WhelkColor.foreground)
      }
      .accessibilityIdentifier("server-health-auto-update")
    }
  }

  @ViewBuilder private func upRows(_ status: ServerHealth) -> some View {
    LabeledContent("Server") {
      Text("Reachable").foregroundStyle(WhelkColor.foreground)
    }
    .accessibilityIdentifier("server-health-reachable")
    LabeledContent("Model") {
      Text(modelLine(status)).foregroundStyle(WhelkColor.foreground)
        .multilineTextAlignment(.trailing)
    }
    .accessibilityIdentifier("server-health-model")
    if !status.modelReady, let gap = status.modelGap {
      Text(gap).font(WhelkFont.text(.footnote)).foregroundStyle(WhelkColor.secondary)
    }
    LabeledContent("Version") {
      Text(status.version).ledgerData()
    }
    if !status.channel.isEmpty {
      LabeledContent("Channel") {
        Text(status.channel).ledgerData()
      }
    }
    if let disk = status.disk {
      LabeledContent("Disk") {
        Text(diskLine(disk)).ledgerData()
          .multilineTextAlignment(.trailing)
      }
      .accessibilityIdentifier("server-health-disk")
    }
  }

  @ViewBuilder private func downRows(_ error: AdapterError) -> some View {
    Label {
      Text(error.userMessage)
    } icon: {
      Image(systemName: "exclamationmark.triangle.fill")
    }
    .font(WhelkFont.text(.footnote))
    .foregroundStyle(WhelkColor.danger)
    .accessibilityIdentifier("server-health-down")
    if health?.mayBeLocked == true {
      Text(
        "If the Mac that runs Whelk Server restarted, FileVault holds it locked. Unlock the Mac, then check again."
      )
      .foregroundStyle(WhelkColor.foreground)
      .accessibilityIdentifier("server-health-locked")
    }
  }

  private func modelLine(_ status: ServerHealth) -> String {
    if status.modelReady {
      return status.model
        ?? String(localized: "Ready", comment: "The model on the server is loaded and ready.")
    }
    return String(localized: "Not ready", comment: "The server has no model that can answer yet.")
  }

  private func diskLine(_ disk: ServerHealth.Disk) -> String {
    let used = Self.bytes(disk.modelsBytes)
    let free = Self.bytes(disk.freeBytes)
    guard let budget = disk.budgetBytes else {
      return String(
        localized: "\(used) used, \(free) free",
        comment: "Disk use on the server. The placeholders are sizes: models, then free space.")
    }
    return String(
      localized: "\(used) used of \(Self.bytes(budget)) budget, \(free) free",
      comment:
        "Disk use on the server with a budget. The placeholders are sizes: models, budget, free space."
    )
  }

  private static func bytes(_ count: Int64) -> String {
    ByteCountFormatter.string(fromByteCount: count, countStyle: .file)
  }

  @ViewBuilder private var memberSection: some View {
    Section {
      if health != nil || !served.isEmpty {
        if served.isEmpty {
          Text(
            servedFailure
              ?? String(
                localized: "The server serves no models.",
                comment: "Shown in the health view when the server lists no model.")
          )
          .foregroundStyle(WhelkColor.foreground)
        }
        ForEach(served, id: \.id) { model in
          Text(model.id).ledgerData().foregroundStyle(WhelkColor.foreground)
        }
      }
    } header: {
      Text("Models").ledgerSectionLabel()
    } footer: {
      Text("The operator of this server pulls, switches and deletes models.")
    }
  }

  @ViewBuilder private func operatorSections(_ report: ModelStoreReport) -> some View {
    Section {
      if report.models.isEmpty {
        Text("No model is pulled yet.").foregroundStyle(WhelkColor.foreground)
      }
      ForEach(report.models) { model in
        pulledRow(model, active: report.isActive(model))
      }
    } header: {
      Text("Pulled models").ledgerSectionLabel()
    } footer: {
      Text("A check mark means that every file matches its SHA-256 hash.")
    }

    if !served.isEmpty {
      Section {
        ForEach(served, id: \.id) { model in
          Text(model.id).ledgerData().foregroundStyle(WhelkColor.foreground)
        }
      } header: {
        Text("Available upstream").ledgerSectionLabel()
      }
    }

    Section {
      TextField("owner/name", text: $pullRepo)
        .foregroundStyle(WhelkColor.foreground)
        .autocorrectionDisabled()
        .accessibilityIdentifier("model-pull-repo")
      TextField("Quant (optional)", text: $pullQuant)
        .foregroundStyle(WhelkColor.foreground)
        .autocorrectionDisabled()
        .accessibilityIdentifier("model-pull-quant")
      Button("Pull the model") { Task { await pull() } }
        .disabled(pullRepo.trimmingCharacters(in: .whitespaces).isEmpty)
        .accessibilityIdentifier("model-pull-button")
      ForEach(report.pulls) { pullRow($0) }
    } header: {
      Text("Pull a model").ledgerSectionLabel()
    }

    Section {
      TextField("Gigabytes (empty for no budget)", text: $budgetText)
        .foregroundStyle(WhelkColor.foreground)
        .accessibilityIdentifier("model-budget-field")
      Button("Set the disk budget") { Task { await saveBudget() } }
        .accessibilityIdentifier("model-budget-save")
    } header: {
      Text("Disk budget").ledgerSectionLabel()
    } footer: {
      Text("A pull that would pass the budget is refused. A restart applies a change.")
    }
  }

  @ViewBuilder private func pulledRow(_ model: PulledModel, active: Bool) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 8) {
        Text(model.repo).foregroundStyle(WhelkColor.foreground)
        if model.verified {
          Image(systemName: "checkmark.seal")
            .foregroundStyle(WhelkColor.accent)
            .accessibilityLabel("Verified by SHA-256")
        }
        Spacer()
        if active { ActivePill() }
      }
      Text(verbatim: "\(model.shortCommit), \(Self.bytes(model.totalBytes))").ledgerData()
      HStack(spacing: 16) {
        if !active {
          Button("Switch to this model") { Task { await activate(model) } }
            .accessibilityIdentifier("model-switch-button")
        }
        Button("Delete", role: .destructive) { deleting = model }
          .accessibilityIdentifier("model-delete-button")
      }
      .buttonStyle(.borderless)
    }
  }

  @ViewBuilder private func pullRow(_ pull: ModelPull) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(pull.repo).ledgerData().foregroundStyle(WhelkColor.foreground)
      switch pull.state {
      case .running:
        ProgressView(value: pull.fraction)
          .tint(WhelkColor.seal)
        Text("\(Self.bytes(pull.bytesDone)) of \(Self.bytes(pull.bytesTotal))").ledgerData()
      case .done:
        Text("Pulled").ledgerData()
      case .failed:
        Text(pull.error ?? String(localized: "The pull failed."))
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.danger)
      }
    }
    .accessibilityIdentifier("model-pull-progress")
  }

  private func refresh() async {
    guard let server = appEnvironment.whelkServer() else { return }
    checking = true
    defer { checking = false }
    failure = nil
    health = nil
    health = await ServerHealthClient.check(baseURL: server.url, token: server.token)
    await loadModels(server)
  }

  private func loadModels(_ server: (url: URL, token: String?)) async {
    if case .down = health { return }
    do {
      report = try await ServerModelsClient.operatorReport(
        baseURL: server.url, token: server.token)
    } catch let error as AdapterError {
      report = nil
      failure = error.userMessage
    } catch {
      report = nil
    }
    update =
      report == nil
      ? nil
      : try? await ServerModelsClient.operatorUpdate(baseURL: server.url, token: server.token)
    do {
      served = try await SeatClient.servedModels(baseURL: server.url, token: server.token)
      servedFailure = nil
    } catch let error as AdapterError {
      servedFailure = error.userMessage
    } catch {
      servedFailure = nil
    }
    await watchPulls(server)
  }

  private func reloadReport(_ server: (url: URL, token: String?)) async {
    do {
      report = try await ServerModelsClient.report(baseURL: server.url, token: server.token)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {}
  }

  private func watchPulls(_ server: (url: URL, token: String?)) async {
    guard !watching else { return }
    watching = true
    defer { watching = false }
    while !Task.isCancelled, report?.pulls.contains(where: { $0.state == .running }) == true {
      try? await Task.sleep(for: .seconds(1))
      await reloadReport(server)
    }
  }

  private func pull() async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    notice = nil
    do {
      try await ServerModelsClient.pull(
        repo: pullRepo.trimmingCharacters(in: .whitespaces),
        quant: pullQuant.trimmingCharacters(in: .whitespaces), baseURL: server.url,
        token: server.token)
      pullRepo = ""
      pullQuant = ""
      await reloadReport(server)
      await watchPulls(server)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func activate(_ model: PulledModel) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    do {
      try await ServerModelsClient.setActiveModel(
        repo: model.repo, baseURL: server.url, token: server.token)
      notice = Self.restartNotice
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func remove(_ model: PulledModel) async {
    guard let server = appEnvironment.whelkServer() else { return }
    deleting = nil
    failure = nil
    do {
      try await ServerModelsClient.remove(
        repo: model.repo, baseURL: server.url, token: server.token)
      await reloadReport(server)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func saveBudget() async {
    guard let server = appEnvironment.whelkServer() else { return }
    let text = budgetText.trimmingCharacters(in: .whitespaces)
    let gigabytes = Int(text)
    guard text.isEmpty || (gigabytes ?? 0) > 0 else {
      failure = String(
        localized: "The budget is a whole number of gigabytes, or empty for no budget.",
        comment: "Shown when the disk budget field holds something that is not a whole number.")
      return
    }
    failure = nil
    do {
      try await ServerModelsClient.setDiskBudget(
        gigabytes: gigabytes, baseURL: server.url, token: server.token)
      notice = Self.restartNotice
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private static var restartNotice: String {
    String(
      localized: "Saved. Restart Whelk Server to apply the change.",
      comment: "Shown after a model setting is written. The server reads it at start.")
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for a model management call.")
  }
}

private struct ActivePill: View {
  var body: some View {
    Text("Active")
      .font(WhelkFont.data(10))
      .textCase(.uppercase)
      .tracking(1.4)
      .foregroundStyle(WhelkColor.sealText)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(WhelkColor.seal, in: Capsule())
  }
}
