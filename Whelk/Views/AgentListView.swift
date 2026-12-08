import SwiftUI
import WhelkKit

struct AgentListView: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  @State private var loaded = false
  @State private var agents: [Agent] = []
  @State private var failure: String?
  @State private var creating = false
  @State private var newName = ""

  var body: some View {
    Form {
      if !loaded {
        Section { ProgressView() }
      } else if agents.isEmpty {
        Section {
          Text("No agents on this server yet.")
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("agents-empty")
        }
      } else {
        Section {
          ForEach(agents) { agent in
            NavigationLink {
              AgentDetailsView(agent: agent)
            } label: {
              row(agent)
            }
            .accessibilityIdentifier("agent-row-\(agent.id)")
          }
        } header: {
          Text("Agents").ledgerSectionLabel()
        } footer: {
          Text("Each agent keeps its own instructions, memory and habits on this server.")
        }
      }
      createSection
      if let failure {
        Section {
          Label {
            Text(failure)
          } icon: {
            Image(systemName: "exclamationmark.triangle.fill")
          }
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.danger)
          .accessibilityIdentifier("agents-error")
        }
      }
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 480, idealWidth: 560, minHeight: 440)
    #endif
    .navigationTitle("Agents")
    .inlineNavigationTitle()
    .task { await load() }
  }

  @ViewBuilder private func row(_ agent: Agent) -> some View {
    HStack(spacing: 10) {
      if !agent.mascot.isEmpty {
        Text(agent.mascot).ledgerData().foregroundStyle(WhelkColor.secondary)
      }
      Text(agent.name).foregroundStyle(WhelkColor.foreground)
    }
  }

  @ViewBuilder private var createSection: some View {
    Section {
      TextField(text: $newName) {
        Text("New agent name")
      }
      .accessibilityIdentifier("agent-new-name")
      Button {
        Task { await create() }
      } label: {
        Text("Add agent")
      }
      .disabled(creating || newName.trimmingCharacters(in: .whitespaces).isEmpty)
      .accessibilityIdentifier("agent-add")
    } header: {
      Text("Add an agent").ledgerSectionLabel()
    }
  }

  private func load() async {
    guard let server = appEnvironment.whelkServer() else {
      loaded = true
      return
    }
    failure = nil
    do {
      agents = try await AgentClient.agents(baseURL: server.url, token: server.token)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    loaded = true
  }

  private func create() async {
    guard let server = appEnvironment.whelkServer() else { return }
    let name = newName.trimmingCharacters(in: .whitespaces)
    guard !name.isEmpty else { return }
    creating = true
    failure = nil
    do {
      let agent = try await AgentClient.createAgent(
        name: name, mascot: "", soul: "", baseURL: server.url, token: server.token)
      agents.append(agent)
      newName = ""
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    creating = false
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for an agent management call.")
  }
}
