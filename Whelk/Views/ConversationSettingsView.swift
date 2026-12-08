import SwiftUI
import WhelkKit

struct ConversationSettingsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  let conversationID: ConversationID

  @State private var record: ConversationRecord?
  @State private var systemPrompt = ""
  @State private var selectedServerID: ServerID?
  @State private var selectedModel: String?
  @State private var servers: [ServerConfig] = []
  @State private var models: [ModelInfo] = []
  @State private var modelLoadError: String?
  @State private var loadingModels = false

  var body: some View {
    NavigationStack {
      form
        #if os(macOS)
          .formStyle(.grouped)
          .frame(minWidth: 460, idealWidth: 500, minHeight: 420)
        #endif
        .navigationTitle("Chat Settings")
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Cancel") { dismiss() }
          }
          ToolbarItem(placement: .confirmationAction) {
            Button("Save", action: save)
          }
        }
        .task {
          load()
          await loadModels(refresh: false)
        }
        .onChange(of: selectedServerID) {
          Task { await loadModels(refresh: false) }
        }
    }
  }

  private var form: some View {
    Form {
      Section("System Prompt") {
        TextField(
          "System Prompt",
          text: $systemPrompt,
          prompt: Text("Uses the app default when empty"),
          axis: .vertical
        )
        .labelsHidden()
        .lineLimit(3...8)
      }

      Section {
        Picker("Server", selection: $selectedServerID) {
          SwiftUI.Text("Automatic").tag(ServerID?.none)
          ForEach(servers) { server in
            SwiftUI.Text(server.name).tag(ServerID?.some(server.id))
          }
          if let selectedServerID, !servers.contains(where: { $0.id == selectedServerID }) {
            SwiftUI.Text("Unavailable server").tag(ServerID?.some(selectedServerID))
          }
        }
        Picker("Model", selection: $selectedModel) {
          SwiftUI.Text("Automatic").tag(String?.none)
          ForEach(models) { model in
            SwiftUI.Text(model.id).tag(String?.some(model.id))
          }
          if let selectedModel, !models.contains(where: { $0.id == selectedModel }) {
            SwiftUI.Text(selectedModel).tag(String?.some(selectedModel))
          }
        }
        if loadingModels {
          HStack {
            ProgressView().controlSize(.small)
            SwiftUI.Text("Loading models…").foregroundStyle(WhelkColor.secondary)
          }
          .font(WhelkFont.text(.footnote))
        }
        if let modelLoadError {
          SwiftUI.Text(modelLoadError)
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.danger)
        }
        Button("Refresh Models") {
          Task { await loadModels(refresh: true) }
        }
        .disabled(resolvedServer == nil || loadingModels)
      }
    }
  }

  private var resolvedServer: ServerConfig? {
    if let selectedServerID {
      return servers.first { $0.id == selectedServerID }
    }
    return servers.first
  }

  private func load() {
    record = try? appEnvironment.conversations.conversation(id: conversationID)
    servers = (try? appEnvironment.servers.chatServers()) ?? []
    systemPrompt = record?.systemPrompt ?? ""
    selectedServerID = record?.serverId
    selectedModel = record?.modelId
  }

  private func loadModels(refresh: Bool) async {
    guard let server = resolvedServer else {
      models = []
      return
    }
    loadingModels = true
    modelLoadError = nil
    defer { loadingModels = false }
    do {
      models = try await appEnvironment.catalog.models(for: server, refresh: refresh)
    } catch let error as AdapterError {
      models = server.cachedModels
      modelLoadError = error.userMessage
    } catch {
      models = server.cachedModels
    }
  }

  private func save() {
    guard var updated = record else {
      dismiss()
      return
    }
    let prompt = systemPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
    updated.systemPrompt = prompt.isEmpty ? nil : prompt
    updated.serverId = selectedServerID
    updated.modelId = selectedModel
    try? appEnvironment.conversations.updateConversation(updated)
    dismiss()
  }
}
