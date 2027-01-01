import SwiftUI
import UniformTypeIdentifiers
import WhelkKit

struct ProjectsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  var onNewChat: (ProjectID) -> Void

  @State private var projects: [ProjectRecord] = []
  @State private var path: [ProjectID] = []

  var body: some View {
    NavigationStack(path: $path) {
      List {
        if projects.isEmpty {
          ContentUnavailableView {
            Label("No projects yet", systemImage: "folder")
          } description: {
            Text(
              "A project pins a system prompt and reference files that every chat inside it shares."
            )
          } actions: {
            Button("Create a project", action: addProject)
              .accessibilityIdentifier("empty-create-project")
          }
        }
        ForEach(projects) { project in
          NavigationLink(value: project.id) {
            VStack(alignment: .leading, spacing: 2) {
              Text(project.name)
              if !project.systemPrompt.isEmpty {
                Text(project.systemPrompt)
                  .font(WhelkFont.text(.caption))
                  .foregroundStyle(WhelkColor.secondary)
                  .lineLimit(1)
              }
            }
          }
        }
        .onDelete(perform: deleteProjects)
      }
      .navigationTitle("Projects")
      .inlineNavigationTitle()
      .navigationDestination(for: ProjectID.self) { id in
        if let project = projects.first(where: { $0.id == id }) {
          ProjectDetailView(project: project, onNewChat: onNewChat, onChanged: reload)
        }
      }
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
        ToolbarItem(placement: .primaryAction) {
          Button(action: addProject) {
            Label("New Project", systemImage: "plus")
          }
          .accessibilityIdentifier("new-project-button")
        }
      }
      #if os(macOS)
        .frame(minWidth: 460, idealWidth: 540, minHeight: 420)
      #endif
      .onAppear(perform: reload)
    }
  }

  private func reload() {
    projects = (try? appEnvironment.projects.projects()) ?? []
  }

  private func addProject() {
    let project = ProjectRecord(
      name: String(
        localized: "New Project", comment: "The name of a new project, which the person can change."
      ))
    try? appEnvironment.projects.save(project)
    reload()
    path = [project.id]
  }

  private func deleteProjects(_ offsets: IndexSet) {
    for index in offsets {
      try? appEnvironment.projects.delete(id: projects[index].id)
    }
    reload()
  }
}

private struct ProjectDetailView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  let project: ProjectRecord
  var onNewChat: (ProjectID) -> Void
  var onChanged: () -> Void

  @State private var name: String
  @State private var systemPrompt: String
  @State private var workspace: String
  @State private var files: [ProjectFileRecord] = []
  @State private var importing = false
  @State private var importNotice: String?
  @State private var workspaceNotice: String?

  init(
    project: ProjectRecord, onNewChat: @escaping (ProjectID) -> Void,
    onChanged: @escaping () -> Void
  ) {
    self.project = project
    self.onNewChat = onNewChat
    self.onChanged = onChanged
    _name = State(initialValue: project.name)
    _systemPrompt = State(initialValue: project.systemPrompt)
    _workspace = State(initialValue: project.workspace ?? "")
  }

  var body: some View {
    Form {
      Section("Name") {
        TextField("Project name", text: $name)
          .accessibilityIdentifier("project-name-field")
      }
      Section {
        NavigationLink {
          BoardView(project: project.id)
        } label: {
          Label("Board", systemImage: "square.grid.2x2")
        }
        .accessibilityIdentifier("project-board-link")
      }
      Section {
        TextField(
          "System Prompt",
          text: $systemPrompt,
          prompt: Text("Shared by every chat in this project"),
          axis: .vertical
        )
        .labelsHidden()
        .lineLimit(3...10)
      } header: {
        Text("System Prompt")
      }
      Section {
        TextField("Workspace", text: $workspace, prompt: Text("/home/you/project"))
          .labelsHidden()
          .autocorrectionDisabled()
          .accessibilityIdentifier("project-workspace-field")
      } header: {
        Text("Workspace on the server")
      } footer: {
        VStack(alignment: .leading, spacing: 4) {
          Text(
            "Where Work runs for chats in this project, as an absolute path on your Whelk Server. Empty uses the server row's workspace."
          )
          if let workspaceNotice {
            Text(workspaceNotice)
              .foregroundStyle(WhelkColor.caution)
          }
        }
      }
      Section {
        ForEach(files) { file in
          HStack {
            Image(systemName: "doc.text")
            VStack(alignment: .leading, spacing: 1) {
              Text(file.filename)
              Text("\(file.content.count) chars")
                .font(WhelkFont.text(.caption))
                .foregroundStyle(WhelkColor.secondary)
            }
          }
        }
        .onDelete(perform: removeFiles)
        Button {
          importing = true
        } label: {
          Label("Add File", systemImage: "plus")
        }
      } header: {
        Text("Files")
      } footer: {
        VStack(alignment: .leading, spacing: 4) {
          Text(
            "Text files (notes, specs, source) whose contents are added as context to every chat in this project."
          )
          if let importNotice {
            Text(importNotice)
              .foregroundStyle(WhelkColor.caution)
          }
        }
      }
      Section {
        Button {
          save()
          onNewChat(project.id)
        } label: {
          Label("New Chat in Project", systemImage: "square.and.pencil")
        }
        .accessibilityIdentifier("new-chat-in-project-button")
      }
    }
    #if os(macOS)
      .formStyle(.grouped)
    #endif
    .navigationTitle(name.isEmpty ? "Project" : name)
    .inlineNavigationTitle()
    .onDisappear(perform: save)
    .onAppear { files = (try? appEnvironment.projects.files(for: project.id)) ?? [] }
    .fileImporter(
      isPresented: $importing,
      allowedContentTypes: [
        .plainText, .text, .sourceCode, .json, .yaml, .xml, .commaSeparatedText,
      ],
      allowsMultipleSelection: true
    ) { result in
      if case .success(let urls) = result { importFiles(urls) }
    }
  }

  private func save() {
    var updated = project
    updated.name =
      name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      ? String(localized: "Untitled Project", comment: "The name of a project that has no name.")
      : name
    updated.systemPrompt = systemPrompt
    do {
      updated.workspace = try workspacePath(raw: workspace)
      workspaceNotice = nil
    } catch {
      workspaceNotice = String(
        localized: "The workspace must be an absolute path, or start with ~.",
        comment: "Shown under the workspace field when the path is relative.")
      return
    }
    try? appEnvironment.projects.save(updated)
    onChanged()
  }

  private func removeFiles(_ offsets: IndexSet) {
    for index in offsets {
      try? appEnvironment.projects.removeFile(id: files[index].id)
    }
    files = (try? appEnvironment.projects.files(for: project.id)) ?? []
  }

  private func importFiles(_ urls: [URL]) {
    var skipped: [String] = []
    for url in urls {
      let scoped = url.startAccessingSecurityScopedResource()
      defer { if scoped { url.stopAccessingSecurityScopedResource() } }
      guard let data = try? Data(contentsOf: url),
        let text = String(data: data, encoding: .utf8)
      else {
        skipped.append(url.lastPathComponent)
        continue
      }
      try? appEnvironment.projects.addFile(
        ProjectFileRecord(projectId: project.id, filename: url.lastPathComponent, content: text)
      )
    }
    files = (try? appEnvironment.projects.files(for: project.id)) ?? []
    importNotice =
      skipped.isEmpty
      ? nil
      : String(
        localized: "Couldn't add (not readable as text): \(skipped.formatted(.list(type: .and)))",
        comment:
          "Shown after a project import. The placeholder lists the file names that were not text.")
  }
}
