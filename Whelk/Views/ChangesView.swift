import SwiftUI
import WhelkKit

@MainActor @Observable
final class ChangesModel {
  private let adapter: WhelkHubAdapter
  private(set) var changeSet: ChangeSet?
  private(set) var rows: [ChangeRow] = []
  private(set) var loadFailed = false
  private(set) var diff: (path: String, patch: String)?
  private(set) var status: String?
  private(set) var failed = false
  private(set) var busy = false
  private(set) var refs: [GitRef] = []
  var selected: String?
  var message = ""
  var refSearch = ""
  var newRefName = ""

  init(adapter: WhelkHubAdapter) {
    self.adapter = adapter
  }

  var shownRefs: [GitRef] {
    filterRefs(refs: refs, query: refSearch)
  }

  func load() async {
    do {
      take(try await adapter.changes())
    } catch {
      loadFailed = true
    }
    await loadRefs()
  }

  func loadRefs() async {
    if let body = try? await adapter.changeRefs() {
      refs = decodeRefs(body: body) ?? []
    }
  }

  func switchRef(_ name: String) async {
    await write("switch-ref", ["ref": name])
    await loadRefs()
  }

  func createRef(worktree: Bool) async {
    let name = newRefName.trimmingCharacters(in: .whitespaces)
    guard !name.isEmpty else { return }
    await write("create-ref", ["name": name, "worktree": worktree ? "true" : "false"])
    if !failed { newRefName = "" }
    await loadRefs()
  }

  func select(_ row: ChangeRow) async {
    selected = row.path
    guard !row.folder else {
      diff = nil
      return
    }
    if let found = try? await adapter.changeDiff(path: row.path), selected == row.path {
      diff = (row.path, found)
    }
  }

  func toggle(_ row: ChangeRow) async {
    await write(row.stage == .staged ? "unstage" : "stage", ["path": row.path])
  }

  func commit() async {
    await write("commit", ["message": message])
    if !failed { message = "" }
  }

  func openPullRequest() async {
    await write("pr", [:])
  }

  func initialize() async {
    await write("init", [:])
  }

  func update() async {
    await write("update", [:])
  }

  func acceptHunk(_ index: UInt32) async {
    guard let path = diff?.path else { return }
    await write("accept-hunk", ["path": path, "hunk": String(index)])
  }

  func rejectHunk(_ index: UInt32) async {
    guard let path = diff?.path else { return }
    await write("reject-hunk", ["path": path, "hunk": String(index)])
  }

  private func write(_ action: String, _ body: [String: String]) async {
    busy = true
    defer { busy = false }
    do {
      let answer = try await adapter.writeChanges(action, body: body)
      failed = false
      if action == "pr" {
        struct Opened: Decodable { var pr: String }
        status = (try? JSONDecoder().decode(Opened.self, from: Data(answer.utf8)))?.pr
      } else if action == "update" {
        struct Updated: Decodable { var said: String }
        status = (try? JSONDecoder().decode(Updated.self, from: Data(answer.utf8)))?.said
      } else {
        status = nil
        take(answer)
      }
      if let selected, let row = rows.first(where: { $0.path == selected }) {
        await select(row)
      }
    } catch {
      failed = true
      if case .http(_, let said) = error as? AdapterError,
        let sentence = AdapterError.serverSentence(in: said)
      {
        status = sentence
      } else {
        status = (error as? AdapterError)?.userMessage ?? error.localizedDescription
      }
    }
  }

  private func take(_ body: String) {
    guard let set = decodeChangeSet(body: body) else {
      loadFailed = true
      return
    }
    changeSet = set
    rows = changeRows(files: set.files)
    loadFailed = false
  }
}

private struct NotARepoNotice: View {
  let busy: Bool
  let onInit: () -> Void

  var body: some View {
    ContentUnavailableView {
      Label {
        SwiftUI.Text("Not a git repository")
      } icon: {
        Image(systemName: "folder")
      }
    } description: {
      SwiftUI.Text(
        "This workspace is not a git repository yet. Start one to track changes, or clone a repo when you set up the workspace."
      )
    } actions: {
      Button("Initialize a repository", action: onInit)
        .disabled(busy)
        .accessibilityIdentifier("changes-init")
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .accessibilityIdentifier("changes-not-a-repo")
  }
}

struct ChangesView: View {
  @Environment(\.dismiss) private var dismiss
  @State var model: ChangesModel
  @State private var pushed = false
  @State private var width: CGFloat = 0
  private var sideBySide: Bool { width >= 640 }

  private var notARepo: Bool {
    guard let set = model.changeSet else { return false }
    return set.branch == nil && set.reason != nil
  }

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        if notARepo {
          NotARepoNotice(busy: model.busy) {
            Task { await model.initialize() }
          }
        } else {
          if sideBySide {
            HStack(spacing: 0) {
              tree.frame(width: 320)
              Rectangle().fill(WhelkColor.hairline).frame(width: 1)
              diffPane
            }
          } else {
            tree
          }
          Rectangle().fill(WhelkColor.hairline).frame(height: 1)
          branchBar
          Rectangle().fill(WhelkColor.hairline).frame(height: 1)
          commitBar
        }
      }
      .background(WhelkColor.background)
      .onGeometryChange(for: CGFloat.self) {
        $0.size.width
      } action: {
        width = $0
      }
      .navigationTitle(Text("Changes"))
      .inlineNavigationTitle()
      .navigationDestination(isPresented: $pushed) { diffPane }
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .task { await model.load() }
    }
    .presentationSizing(.page)
    #if os(macOS)
      .frame(minWidth: 820, minHeight: 540)
    #endif
    .accessibilityIdentifier("changes-view")
  }

  private var branchBar: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(spacing: 8) {
        Menu {
          if model.shownRefs.isEmpty {
            Text("No branch matches")
          }
          ForEach(model.shownRefs, id: \.name) { ref in
            Button {
              Task { await model.switchRef(ref.name) }
            } label: {
              HStack(spacing: 4) {
                Text(verbatim: ref.name)
                if ref.current {
                  Text("current")
                } else {
                  Text(verbatim: ref.kind)
                }
              }
            }
            .disabled(ref.current || ref.kind != "branch" || model.busy)
            .accessibilityIdentifier("switch-ref-\(ref.name)")
          }
        } label: {
          Label {
            if let branch = model.changeSet?.branch {
              Text(verbatim: branch)
            } else {
              Text("No branch")
            }
          } icon: {
            Image(systemName: "arrow.triangle.branch")
          }
          .font(WhelkFont.text(.footnote))
        }
        .accessibilityIdentifier("ref-menu")
        TextField("Find a branch or worktree", text: $model.refSearch)
          .textFieldStyle(.roundedBorder)
          .accessibilityIdentifier("ref-search")
      }
      HStack(spacing: 8) {
        TextField("New branch name", text: $model.newRefName)
          .textFieldStyle(.roundedBorder)
          .accessibilityIdentifier("new-ref-name")
        Button("Branch") { Task { await model.createRef(worktree: false) } }
          .disabled(model.busy)
          .accessibilityIdentifier("create-branch")
        Button("Worktree") { Task { await model.createRef(worktree: true) } }
          .disabled(model.busy)
          .accessibilityIdentifier("create-worktree")
      }
    }
    .padding(.horizontal)
    .padding(.vertical, 8)
    .background(WhelkColor.surface)
  }

  @ViewBuilder private var tree: some View {
    List {
      if let branch = model.changeSet?.branch {
        Text(branch).ledgerData(11).listRowBackground(WhelkColor.background)
      }
      ForEach(model.rows, id: \.path) { row in
        treeRow(row).listRowBackground(rowBackground(row))
      }
    }
    .listStyle(.plain)
    .scrollContentBackground(.hidden)
    .overlay {
      if model.rows.isEmpty, model.changeSet != nil || model.loadFailed {
        ContentUnavailableView(
          model.loadFailed ? "Couldn't load changes" : "No changes",
          systemImage: model.loadFailed ? "exclamationmark.triangle" : "checkmark.circle",
          description: Text(
            model.loadFailed
              ? "Is the agent server still reachable?"
              : "The session's workspace matches its last commit."))
      }
    }
  }

  private func rowBackground(_ row: ChangeRow) -> Color {
    sideBySide && model.selected == row.path ? WhelkColor.surface : WhelkColor.background
  }

  @ViewBuilder private func treeRow(_ row: ChangeRow) -> some View {
    HStack(spacing: 8) {
      Button {
        Task { await model.toggle(row) }
      } label: {
        Image(systemName: stageSymbol(row.stage))
          .foregroundStyle(WhelkColor.accent)
      }
      .buttonStyle(.plain)
      .disabled(model.busy)
      .accessibilityLabel(Text(verbatim: row.name))
      .accessibilityAddTraits(row.stage == .staged ? .isSelected : [])
      .accessibilityIdentifier("stage-\(row.path)")
      Button {
        pushed = !sideBySide && !row.folder
        Task { await model.select(row) }
      } label: {
        rowLabel(row)
      }
      .buttonStyle(.plain)
      .accessibilityIdentifier("change-\(row.path)")
    }
    .padding(.leading, CGFloat(row.depth) * 14)
    .overlay(alignment: .leading) {
      if sideBySide, model.selected == row.path {
        Rectangle().fill(WhelkColor.accent).frame(width: 2).offset(x: -12)
      }
    }
  }

  private func rowLabel(_ row: ChangeRow) -> some View {
    HStack {
      Text(row.folder ? "\(row.name)/" : row.name)
        .ledgerData(13)
        .foregroundStyle(WhelkColor.foreground)
        .lineLimit(1)
        .truncationMode(.middle)
      Spacer(minLength: 4)
      Text(row.status).ledgerData(11)
    }
    .contentShape(Rectangle())
  }

  private func stageSymbol(_ stage: StageState) -> String {
    switch stage {
    case .staged: "checkmark.square.fill"
    case .partial: "minus.square"
    case .unstaged: "square"
    }
  }

  @ViewBuilder private var diffPane: some View {
    ScrollView([.vertical, .horizontal]) {
      if let diff = model.diff {
        VStack(alignment: .leading, spacing: 12) {
          Text(diff.path).ledgerData(12)
          let hunks = splitHunks(patch: diff.patch)
          if hunks.isEmpty {
            PatchText(patch: diff.patch)
          } else {
            ForEach(hunks, id: \.index) { hunk in
              hunkView(hunk)
            }
          }
        }
        .padding()
        .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(WhelkColor.background)
  }

  @ViewBuilder private func hunkView(_ hunk: DiffHunk) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 12) {
        Spacer(minLength: 0)
        Button("Accept hunk") { Task { await model.acceptHunk(hunk.index) } }
          .disabled(model.busy)
          .accessibilityIdentifier("accept-hunk-\(hunk.index)")
        Button("Reject hunk") { Task { await model.rejectHunk(hunk.index) } }
          .disabled(model.busy)
          .accessibilityIdentifier("reject-hunk-\(hunk.index)")
      }
      .font(WhelkFont.text(.footnote))
      .buttonStyle(.plain)
      .foregroundStyle(WhelkColor.accent)
      PatchText(patch: hunkBody(hunk))
    }
  }

  private func hunkBody(_ hunk: DiffHunk) -> String {
    if let range = hunk.patch.range(of: hunk.header) {
      return String(hunk.patch[range.lowerBound...])
    }
    return hunk.patch
  }

  private var commitBar: some View {
    VStack(alignment: .leading, spacing: 8) {
      if let status = model.status {
        Text(status)
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(model.failed ? WhelkColor.danger : WhelkColor.foreground)
          .textSelection(.enabled)
          .accessibilityIdentifier("changes-status")
      }
      HStack {
        TextField("Commit message", text: $model.message)
          .textFieldStyle(.roundedBorder)
          .accessibilityIdentifier("commit-message")
        Button("Commit") { Task { await model.commit() } }
          .buttonStyle(.bordered)
          .disabled(model.busy || model.message.trimmingCharacters(in: .whitespaces).isEmpty)
          .accessibilityIdentifier("commit-button")
      }
      HStack {
        Button("Update from upstream") { Task { await model.update() } }
          .buttonStyle(.bordered)
          .disabled(model.busy)
          .accessibilityIdentifier("update-upstream-button")
        Button("Open a PR") { Task { await model.openPullRequest() } }
          .buttonStyle(.bordered)
          .disabled(model.busy)
          .accessibilityIdentifier("open-pr-button")
      }
    }
    .padding()
    .background(WhelkColor.surface)
  }
}
