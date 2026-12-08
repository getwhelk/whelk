import SwiftUI
import WhelkKit

struct AgentDetailsView: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  let agent: Agent

  @State private var soul = ""
  @State private var savingSoul = false
  @State private var memory: [MemoryEntry] = []
  @State private var newMemory = ""
  @State private var habits: [Habit] = []
  @State private var loaded = false
  @State private var failure: String?
  @State private var notice: String?

  var body: some View {
    Form {
      instructionsSection
      memorySection
      habitsSection
      messages
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 520, idealWidth: 600, minHeight: 500)
    #endif
    .navigationTitle(agent.name)
    .inlineNavigationTitle()
    .task { await load() }
  }

  @ViewBuilder private var instructionsSection: some View {
    Section {
      TextEditor(text: $soul)
        .frame(minHeight: 120)
        .foregroundStyle(WhelkColor.foreground)
        .accessibilityIdentifier("agent-soul")
      Button {
        Task { await saveSoul() }
      } label: {
        Text("Save instructions")
      }
      .disabled(savingSoul)
      .accessibilityIdentifier("agent-soul-save")
    } header: {
      Text("Instructions").ledgerSectionLabel()
    } footer: {
      Text("The agent follows these standing instructions on every turn.")
    }
  }

  @ViewBuilder private var memorySection: some View {
    Section {
      if memory.isEmpty {
        Text("No memory yet.").foregroundStyle(WhelkColor.foreground)
      } else {
        ForEach(memory) { entry in
          VStack(alignment: .leading, spacing: 6) {
            Text(entry.text).foregroundStyle(WhelkColor.foreground)
            Button("Forget", role: .destructive) { Task { await forgetMemory(entry) } }
              .buttonStyle(.borderless)
              .accessibilityIdentifier("agent-memory-forget-\(entry.id)")
          }
        }
      }
      TextField(text: $newMemory) {
        Text("Add a fact to remember")
      }
      .accessibilityIdentifier("agent-memory-new")
      Button {
        Task { await addMemory() }
      } label: {
        Text("Remember")
      }
      .disabled(newMemory.trimmingCharacters(in: .whitespaces).isEmpty)
      .accessibilityIdentifier("agent-memory-add")
    } header: {
      Text("Memory").ledgerSectionLabel()
    } footer: {
      Text("Facts the agent carries across chats. Forget removes one and cannot be undone.")
    }
  }

  @ViewBuilder private var habitsSection: some View {
    Section {
      if habits.isEmpty {
        Text("No habits yet.").foregroundStyle(WhelkColor.foreground)
      } else {
        ForEach(habits) { habit in habitRow(habit) }
      }
    } header: {
      Text("Habits").ledgerSectionLabel()
    } footer: {
      Text("A habit runs on the server, on a schedule, even while every app is closed.")
    }
  }

  @ViewBuilder private func habitRow(_ habit: Habit) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(habit.prompt).foregroundStyle(WhelkColor.foreground)
      Text(cadenceLine(habit.cadence)).ledgerData().foregroundStyle(WhelkColor.secondary)
      if let outcome = habit.lastOutcome {
        Text(lastRunLine(outcome)).ledgerData().foregroundStyle(WhelkColor.secondary)
      }
      HStack(spacing: 12) {
        Button(habit.paused ? "Resume" : "Pause") {
          Task { await pause(habit, paused: !habit.paused) }
        }
        .buttonStyle(.borderless)
        .accessibilityIdentifier("agent-habit-pause-\(habit.id)")
        Button("Run now") { Task { await run(habit) } }
          .buttonStyle(.borderless)
          .accessibilityIdentifier("agent-habit-run-\(habit.id)")
        Button("Forget", role: .destructive) { Task { await forgetHabit(habit) } }
          .buttonStyle(.borderless)
          .accessibilityIdentifier("agent-habit-forget-\(habit.id)")
      }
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
        .accessibilityIdentifier("agent-error")
      }
    }
    if let notice {
      Section {
        Text(notice).foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("agent-notice")
      }
    }
  }

  private func cadenceLine(_ cadence: HabitCadence) -> String {
    switch cadence.every {
    case "hourly":
      return String(localized: "Every hour", comment: "A habit cadence line.")
    case "daily":
      return String(localized: "Every day", comment: "A habit cadence line.")
    case "weekdays":
      return String(localized: "Every weekday", comment: "A habit cadence line.")
    case "weekly":
      return String(localized: "Every week", comment: "A habit cadence line.")
    default:
      return cadence.every
    }
  }

  private func lastRunLine(_ outcome: String) -> String {
    switch outcome {
    case "posted":
      return String(localized: "Last run: posted a finding", comment: "A habit's last outcome.")
    case "quiet":
      return String(localized: "Last run: nothing to report", comment: "A habit's last outcome.")
    case "skipped":
      return String(localized: "Last run: skipped", comment: "A habit's last outcome.")
    default:
      return outcome
    }
  }

  private func load() async {
    soul = agent.soul
    guard let server = appEnvironment.whelkServer() else {
      loaded = true
      return
    }
    failure = nil
    do {
      memory = try await AgentClient.memory(id: agent.id, baseURL: server.url, token: server.token)
      habits = try await AgentClient.habits(id: agent.id, baseURL: server.url, token: server.token)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    loaded = true
  }

  private func saveSoul() async {
    guard let server = appEnvironment.whelkServer() else { return }
    savingSoul = true
    failure = nil
    notice = nil
    do {
      _ = try await AgentClient.updateSoul(
        id: agent.id, soul: soul, baseURL: server.url, token: server.token)
      notice = String(
        localized: "Saved the instructions.", comment: "Shown after agent instructions are saved.")
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    savingSoul = false
  }

  private func addMemory() async {
    guard let server = appEnvironment.whelkServer() else { return }
    let text = newMemory.trimmingCharacters(in: .whitespaces)
    guard !text.isEmpty else { return }
    failure = nil
    do {
      let entry = try await AgentClient.addMemory(
        id: agent.id, text: text, baseURL: server.url, token: server.token)
      memory.insert(entry, at: 0)
      newMemory = ""
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func forgetMemory(_ entry: MemoryEntry) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    do {
      let removed = try await AgentClient.forgetMemory(
        id: agent.id, entry: entry.id, baseURL: server.url, token: server.token)
      memory.removeAll { removed.contains($0.id) }
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func pause(_ habit: Habit, paused: Bool) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    do {
      let updated = try await AgentClient.pauseHabit(
        id: agent.id, habit: habit.id, paused: paused, baseURL: server.url, token: server.token)
      if let index = habits.firstIndex(where: { $0.id == habit.id }) {
        habits[index] = updated
      }
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func run(_ habit: Habit) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    notice = nil
    do {
      try await AgentClient.runHabit(
        id: agent.id, habit: habit.id, baseURL: server.url, token: server.token)
      notice = String(
        localized: "Running the habit now.", comment: "Shown after a habit is asked to run now.")
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func forgetHabit(_ habit: Habit) async {
    guard let server = appEnvironment.whelkServer() else { return }
    failure = nil
    do {
      try await AgentClient.forgetHabit(
        id: agent.id, habit: habit.id, baseURL: server.url, token: server.token)
      habits.removeAll { $0.id == habit.id }
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for an agent management call.")
  }
}
