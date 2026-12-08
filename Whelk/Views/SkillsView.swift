import SwiftUI
import WhelkKit

struct SkillsView: View {
  let conversationID: ConversationID

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss
  @State private var state: LoadState = .loading
  @State private var enabled: Set<String> = []

  private enum LoadState {
    case loading
    case noServer
    case loaded([SkillSummary])
    case failed
  }

  var body: some View {
    NavigationStack {
      content
        .navigationTitle("Skills")
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Done") { dismiss() }
          }
        }
        .task { await load() }
    }
    #if os(macOS)
      .frame(minWidth: 420, idealWidth: 460, minHeight: 360)
    #endif
  }

  @ViewBuilder private var content: some View {
    switch state {
    case .loading:
      ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
    case .noServer:
      ContentUnavailableView {
        Label("No server yet", systemImage: "hammer")
      } description: {
        Text("Add a Whelk Server to turn on the skills it offers for this session.")
      }
    case .failed:
      ContentUnavailableView {
        Label("Can't reach your server", systemImage: "hammer")
      } description: {
        Text("The server did not answer. Check that it is on, then try again.")
      }
    case .loaded(let skills) where skills.isEmpty:
      ContentUnavailableView {
        Label("No skills yet", systemImage: "hammer")
      } description: {
        Text("This server offers no skills.")
      }
    case .loaded(let skills):
      Form {
        Section {
          ForEach(skills) { skill in
            Toggle(
              isOn: Binding(
                get: { enabled.contains(skill.id) },
                set: { on in toggle(skill.id, on: on) }
              )
            ) {
              VStack(alignment: .leading, spacing: 2) {
                SwiftUI.Text(skill.name)
                  .foregroundStyle(WhelkColor.foreground)
                if !skill.description.isEmpty {
                  SwiftUI.Text(skill.description)
                    .font(WhelkFont.text(.footnote))
                    .foregroundStyle(WhelkColor.secondary)
                }
              }
            }
          }
        } header: {
          SwiftUI.Text("Turn on the skills for this session.")
        } footer: {
          SwiftUI.Text("Skills apply when the session starts.")
        }
      }
      #if os(macOS)
        .formStyle(.grouped)
      #endif
    }
  }

  private func load() async {
    enabled = Set(SessionCapabilities.skills(for: conversationID))
    do {
      guard let skills = try await appEnvironment.fetchSkills(for: conversationID) else {
        state = .noServer
        return
      }
      state = .loaded(skills)
    } catch {
      state = .failed
    }
  }

  private func toggle(_ id: String, on: Bool) {
    if on {
      enabled.insert(id)
    } else {
      enabled.remove(id)
    }
    SessionCapabilities.setSkills(Array(enabled), for: conversationID)
  }
}
