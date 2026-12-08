import SwiftUI
import WhelkKit

struct MemoryView: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  @State private var loaded = false
  @State private var entries: [MemoryEntry] = []
  @State private var forgetting: MemoryEntry?
  @State private var notice: String?
  @State private var failure: String?

  var body: some View {
    Form {
      if !loaded {
        Section { ProgressView() }
      } else if entries.isEmpty {
        Section {
          Text("No memories yet. The agent saves a memory when you ask it to remember something.")
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("memory-empty")
        }
      } else {
        Section {
          ForEach(entries) { entry in row(entry) }
        } header: {
          Text("Memories").ledgerSectionLabel()
        } footer: {
          Text("Forget removes a memory and anything the agent derived from it.")
        }
      }
      messages
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 480, idealWidth: 560, minHeight: 440)
    #endif
    .navigationTitle("Memory")
    .inlineNavigationTitle()
    .task { await load() }
    .confirmationDialog(
      Text("Forget this memory?"), isPresented: forgetConfirmation, presenting: forgetting
    ) { entry in
      Button("Forget", role: .destructive) { Task { await forget(entry) } }
      Button("Cancel", role: .cancel) {}
    } message: { _ in
      Text("Anything the agent derived from it is removed too. This cannot be undone.")
    }
  }

  @ViewBuilder private func row(_ entry: MemoryEntry) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(entry.text).foregroundStyle(WhelkColor.foreground)
      HStack(spacing: 8) {
        Text(verbatim: "#\(entry.id)").ledgerData().foregroundStyle(WhelkColor.secondary)
        if entry.parentID != nil {
          Text("derived").ledgerData().foregroundStyle(WhelkColor.secondary)
        }
        if !entry.tags.isEmpty {
          Text(verbatim: entry.tags.map { "#\($0)" }.joined(separator: " "))
            .ledgerData().foregroundStyle(WhelkColor.secondary)
        }
        Spacer()
        if entry.createdAt > 0 {
          Text(Date(timeIntervalSince1970: TimeInterval(entry.createdAt)), style: .date)
            .ledgerData().foregroundStyle(WhelkColor.secondary)
        }
      }
      Button("Forget", role: .destructive) { forgetting = entry }
        .buttonStyle(.borderless)
        .accessibilityIdentifier("memory-forget-\(entry.id)")
    }
  }

  @ViewBuilder private var messages: some View {
    if let failure {
      Section {
        Label {
          Text(failure)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
        }
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.danger)
        .accessibilityIdentifier("memory-error")
      }
    }
    if let notice {
      Section {
        Text(notice)
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("memory-notice")
      }
    }
  }

  private var forgetConfirmation: Binding<Bool> {
    Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } })
  }

  private func load() async {
    guard let server = appEnvironment.whelkServer() else {
      loaded = true
      return
    }
    failure = nil
    do {
      entries = try await ConnectorSetupClient.memoryEntries(
        baseURL: server.url, token: server.token)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    loaded = true
  }

  private func forget(_ entry: MemoryEntry) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    notice = nil
    do {
      let removed = try await ConnectorSetupClient.forgetMemory(
        id: entry.id, baseURL: server.url, token: server.token)
      entries.removeAll { removed.contains($0.id) }
      let derived = removed.count - 1
      notice =
        derived > 0
        ? String(
          localized: "Forgot the memory and \(derived) derived from it.",
          comment: "Shown after a memory with derived memories is forgotten.")
        : String(
          localized: "Forgot the memory.", comment: "Shown after a single memory is forgotten.")
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for a memory management call.")
  }
}
