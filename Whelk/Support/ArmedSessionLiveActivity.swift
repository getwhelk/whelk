#if os(iOS)
  import ActivityKit
  import Foundation
  import WhelkKit

  @MainActor
  enum ArmedSessionLiveActivity {
    private static var active: [ConversationID: String] = [:]

    private static var work: [ConversationID: Task<Void, Never>] = [:]

    private static func enqueue(
      _ conversation: ConversationID, _ operation: @escaping @Sendable () async -> Void
    ) {
      let previous = work[conversation]
      let task = Task { @MainActor in
        await previous?.value
        await operation()
      }
      work[conversation] = task
      Task { @MainActor in
        await task.value
        if work[conversation] == task {
          work[conversation] = nil
        }
      }
    }

    private static func activity(_ id: String) -> Activity<ArmedSessionAttributes>? {
      Activity<ArmedSessionAttributes>.activities.first { $0.id == id }
    }

    private nonisolated static func endActivity(_ id: String) async {
      await Activity<ArmedSessionAttributes>.activities
        .first { $0.id == id }?
        .end(nil, dismissalPolicy: .immediate)
    }

    private nonisolated static func updateActivity(
      _ id: String, to state: ArmedSessionAttributes.ContentState
    ) async {
      await Activity<ArmedSessionAttributes>.activities
        .first { $0.id == id }?
        .update(ActivityContent(state: state, staleDate: nil))
    }

    private static var enabled: Bool {
      ActivityAuthorizationInfo().areActivitiesEnabled
    }

    static func endOrphaned() async {
      for activity in Activity<ArmedSessionAttributes>.activities {
        await activity.end(nil, dismissalPolicy: .immediate)
      }
    }

    static func start(conversation: ConversationID, name: String, host: String?) {
      guard enabled else { return }
      end(conversation: conversation)
      let attributes = ArmedSessionAttributes(sessionName: name, host: host)
      let state = ArmedSessionAttributes.ContentState(phase: .working, since: Date())
      active[conversation] = try? Activity.request(
        attributes: attributes,
        content: .init(state: state, staleDate: nil)
      ).id
    }

    static func waitingForApproval(conversation: ConversationID) {
      update(conversation: conversation) { state in
        ArmedSessionAttributes.ContentState(phase: .waitingForYou, since: state.since)
      }
    }

    static func resumed(conversation: ConversationID) {
      update(conversation: conversation) { state in
        ArmedSessionAttributes.ContentState(phase: .working, since: state.since)
      }
    }

    static func end(conversation: ConversationID) {
      guard let id = active.removeValue(forKey: conversation) else { return }
      enqueue(conversation) { await endActivity(id) }
    }

    private static func update(
      conversation: ConversationID,
      _ transform: (ArmedSessionAttributes.ContentState) -> ArmedSessionAttributes.ContentState
    ) {
      guard let id = active[conversation], let current = activity(id) else { return }
      let next = transform(current.content.state)
      enqueue(conversation) { await updateActivity(id, to: next) }
    }
  }
#endif
