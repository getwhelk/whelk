import SwiftUI
import WhelkKit

struct BrainMemoryView: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  @State private var loaded = false
  @State private var episodes: [BrainEpisode] = []
  @State private var forgetting: BrainEpisode?
  @State private var notice: String?
  @State private var failure: String?

  var body: some View {
    Form {
      if !loaded {
        Section { ProgressView() }
      } else if episodes.isEmpty {
        Section {
          Text("No memories in the org brain yet.")
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("brain-empty")
        }
      } else {
        Section {
          ForEach(episodes) { episode in row(episode) }
        } header: {
          Text("Org brain").ledgerSectionLabel()
        } footer: {
          Text(
            "These memories live on this server and everyone on it shares them. Forget removes a memory for everyone, and you cannot undo it."
          )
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
    .navigationTitle("Org brain")
    .inlineNavigationTitle()
    .task { await load() }
    .confirmationDialog(
      Text("Forget this memory for everyone?"), isPresented: forgetConfirmation,
      presenting: forgetting
    ) { episode in
      Button("Forget", role: .destructive) { Task { await forget(episode) } }
      Button("Cancel", role: .cancel) {}
    } message: { _ in
      Text(
        "This removes the memory from the org brain for everyone on this server. You cannot undo it."
      )
    }
  }

  @ViewBuilder private func row(_ episode: BrainEpisode) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(episode.text).foregroundStyle(WhelkColor.foreground)
      HStack(spacing: 8) {
        if !episode.label.isEmpty {
          Text(episode.label).ledgerData().foregroundStyle(WhelkColor.secondary)
        }
        Spacer()
      }
      Button("Forget", role: .destructive) { forgetting = episode }
        .buttonStyle(.borderless)
        .accessibilityIdentifier("brain-forget-\(episode.uuid)")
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
        .accessibilityIdentifier("brain-error")
      }
    }
    if let notice {
      Section {
        Text(notice)
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("brain-notice")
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
      episodes = try await ConnectorSetupClient.brainEpisodes(
        baseURL: server.url, token: server.token)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    loaded = true
  }

  private func forget(_ episode: BrainEpisode) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    notice = nil
    do {
      let message = try await ConnectorSetupClient.forgetBrainEpisode(
        uuid: episode.uuid, baseURL: server.url, token: server.token)
      episodes.removeAll { $0.uuid == episode.uuid }
      notice =
        message.isEmpty
        ? String(
          localized: "Forgot the memory from the org brain.",
          comment: "Shown after an org brain memory is forgotten.")
        : message
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for an org brain management call.")
  }
}
