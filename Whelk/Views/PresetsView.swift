import SwiftUI
import UniformTypeIdentifiers
import WhelkKit

struct PresetsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  var onStart: (PresetRecord) -> Void

  @State private var presets: [PresetRecord] = []
  @State private var editing: PresetRecord?
  @State private var importing = false
  @State private var exporting: PresetDocument?
  @State private var notice: String?

  var body: some View {
    List {
      if presets.isEmpty {
        Text(
          "No presets yet. A preset saves a system prompt, a model and a set of connectors so you can start the same kind of chat again."
        )
        .font(WhelkFont.ui(13))
        .foregroundStyle(WhelkColor.foreground)
      }
      ForEach(presets) { preset in
        PresetRow(preset: preset)
          .contentShape(Rectangle())
          .onTapGesture { onStart(preset) }
          .accessibilityAddTraits(.isButton)
          .swipeActions(edge: .trailing, allowsFullSwipe: true) {
            Button(role: .destructive) {
              delete(preset)
            } label: {
              Label("Delete", systemImage: "trash")
            }
          }
          .contextMenu {
            Button {
              editing = preset
            } label: {
              Label("Edit", systemImage: "pencil")
            }
            Button {
              export(preset)
            } label: {
              Label("Export…", systemImage: "square.and.arrow.up")
            }
            Button(role: .destructive) {
              delete(preset)
            } label: {
              Label("Delete", systemImage: "trash")
            }
          }
      }
    }
    .navigationTitle("Presets")
    .toolbar {
      ToolbarItem(placement: .primaryAction) {
        Menu {
          Button {
            editing = PresetRecord(name: "")
          } label: {
            Label("New Preset", systemImage: "plus")
          }
          Button {
            importing = true
          } label: {
            Label("Import…", systemImage: "square.and.arrow.down")
          }
        } label: {
          Image(systemName: "plus")
        }
        .accessibilityLabel("Add Preset")
      }
    }
    .ledgerSheet(item: $editing) { preset in
      PresetEditor(preset: preset, knownModels: knownModels) { saved in
        save(saved)
        editing = nil
      } onCancel: {
        editing = nil
      }
    }
    .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
      importPreset(result)
    }
    .fileExporter(
      isPresented: Binding(get: { exporting != nil }, set: { if !$0 { exporting = nil } }),
      document: exporting,
      contentType: .json,
      defaultFilename: exporting?.suggestedName ?? "preset"
    ) { _ in
      exporting = nil
    }
    .alert(
      "Presets", isPresented: Binding(get: { notice != nil }, set: { if !$0 { notice = nil } })
    ) {
      Button("OK") { notice = nil }
    } message: {
      Text(notice ?? "")
    }
    .onAppear(perform: reload)
  }

  private var knownModels: [String] {
    let rows = (try? appEnvironment.servers.servers()) ?? []
    var seen: Set<String> = []
    return rows.flatMap(\.cachedModels).map(\.id).filter { seen.insert($0).inserted }
  }

  private func reload() {
    presets = (try? appEnvironment.presets.presets()) ?? []
  }

  private func save(_ preset: PresetRecord) {
    do {
      try appEnvironment.presets.save(preset)
      reload()
    } catch {
      notice = String(
        localized: "Couldn't save that preset. Try again.",
        comment: "Shown when saving a preset to local storage fails."
      )
    }
  }

  private func delete(_ preset: PresetRecord) {
    try? appEnvironment.presets.delete(id: preset.id)
    reload()
  }

  private func export(_ preset: PresetRecord) {
    guard let data = try? appEnvironment.presets.encode(preset, stamp: stampForExport) else {
      notice = String(
        localized: "Couldn't export that preset.",
        comment: "Shown when a preset can't be encoded to a file."
      )
      return
    }
    exporting = PresetDocument(data: data, suggestedName: preset.name)
  }

  private func importPreset(_ result: Result<URL, Error>) {
    guard case .success(let url) = result else { return }
    let scoped = url.startAccessingSecurityScopedResource()
    defer {
      if scoped { url.stopAccessingSecurityScopedResource() }
    }
    do {
      let data = try Data(contentsOf: url)
      let shared = try appEnvironment.presets.decode(data)
      try appEnvironment.presets.importPreset(
        repairingStamp(shared), arrivedAs: PresetArrival.url)
      reload()
    } catch let error as PresetImportError {
      notice = error.userMessage
    } catch {
      notice = PresetImportError.malformed.userMessage
    }
  }
}

private struct PresetRow: View {
  let preset: PresetRecord

  var body: some View {
    VStack(alignment: .leading, spacing: 3) {
      Text(preset.name.isEmpty ? "Untitled" : preset.name)
        .foregroundStyle(WhelkColor.foreground)
      if !preset.systemPrompt.isEmpty {
        Text(preset.systemPrompt)
          .font(WhelkFont.ui(12))
          .foregroundStyle(WhelkColor.secondary)
          .lineLimit(2)
      }
      HStack(spacing: 8) {
        if let model = preset.modelID, !model.isEmpty {
          Label(model, systemImage: "cpu")
            .font(WhelkFont.data(11))
        }
        if !preset.connectorIDs.isEmpty {
          Label(
            "\(preset.connectorIDs.count) connectors",
            systemImage: "puzzlepiece.extension"
          )
          .font(WhelkFont.ui(11))
        }
        if let author = preset.author, !author.isEmpty {
          Label(author, systemImage: "person")
            .font(WhelkFont.ui(11))
        }
      }
      .foregroundStyle(WhelkColor.secondary)

      if let status, let note = PresetProvenanceNote.sentence(for: status, origin: preset.origin) {
        Text(note)
          .font(WhelkFont.ui(11))
          .foregroundStyle(
            PresetProvenanceNote.isFailure(status) ? WhelkColor.danger : WhelkColor.foreground
          )
      }
    }
    .padding(.vertical, 2)
  }

  private var status: ProvenanceStatus? {
    guard preset.fingerprint != nil || preset.origin != nil else { return nil }
    return provenance(of: preset)
  }
}

private struct PresetEditor: View {
  @State private var draft: PresetRecord
  let knownModels: [String]
  var onSave: (PresetRecord) -> Void
  var onCancel: () -> Void

  init(
    preset: PresetRecord, knownModels: [String],
    onSave: @escaping (PresetRecord) -> Void, onCancel: @escaping () -> Void
  ) {
    _draft = State(initialValue: preset)
    self.knownModels = knownModels
    self.onSave = onSave
    self.onCancel = onCancel
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField("Name", text: $draft.name, prompt: Text("A short name"))
            .labelsHidden()
        } header: {
          Text("Name").ledgerSectionLabel()
        }
        Section {
          TextEditor(text: $draft.systemPrompt)
            .frame(minHeight: 120)
        } header: {
          Text("System Prompt").ledgerSectionLabel()
        }
        Section {
          TextField(
            "Model",
            text: Binding(
              get: { draft.modelID ?? "" },
              set: { draft.modelID = $0.isEmpty ? nil : $0 }
            ),
            prompt: Text("An id the server serves")
          )
          .labelsHidden()
          .noAutocapitalization()
          .autocorrectionDisabled()

          ForEach(knownModels, id: \.self) { id in
            Button {
              draft.modelID = (draft.modelID == id) ? nil : id
            } label: {
              HStack {
                Text(id).font(WhelkFont.data(14)).foregroundStyle(WhelkColor.foreground)
                Spacer()
                if draft.modelID == id {
                  Image(systemName: "checkmark").foregroundStyle(WhelkColor.accent)
                    .accessibilityHidden(true)
                }
              }
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(draft.modelID == id ? .isSelected : [])
          }
        } header: {
          Text("Model").ledgerSectionLabel()
        } footer: {
          Text("Leave empty to use whichever model the chat would otherwise pick.")
        }
      }
      .navigationTitle(
        draft.name.isEmpty
          ? String(
            localized: "New Preset",
            comment: "The title of the preset editor while the preset has no name.") : draft.name
      )
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel", action: onCancel)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save") { onSave(draft) }
            .disabled(draft.name.trimmingCharacters(in: .whitespaces).isEmpty)
        }
      }
    }
  }
}

struct PresetDocument: FileDocument {
  static let readableContentTypes = [UTType.json]

  let data: Data
  let suggestedName: String

  init(data: Data, suggestedName: String) {
    self.data = data
    self.suggestedName = suggestedName
  }

  init(configuration: ReadConfiguration) throws {
    data = configuration.file.regularFileContents ?? Data()
    suggestedName = "preset"
  }

  func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
    FileWrapper(regularFileWithContents: data)
  }
}
