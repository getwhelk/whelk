#if os(iOS) || os(macOS)
  import Foundation
  import UserNotifications
  import WhelkKit

  @MainActor
  enum SessionAlerts {
    private static let categoryPrefix = "whelk.permission."

    static var visibleConversations: Set<ConversationID> = []

    private static var registered: Set<UNNotificationCategory> = []

    private static var alerted: [ConversationID: PermissionRequestID] = [:]

    static func alerted(for conversation: ConversationID) -> PermissionRequestID? {
      alerted[conversation]
    }

    static func requestAuthorization() async -> Bool {
      (try? await UNUserNotificationCenter.current()
        .requestAuthorization(options: [.alert, .sound])) ?? false
    }

    @discardableResult
    static func reconcile(
      pending: PermissionRequest?,
      conversation: ConversationID,
      name: () -> String?
    ) async -> AlertPolicy.Action {
      let previous = alerted[conversation]
      let action = AlertPolicy.decide(
        AlertPolicy.State(
          pending: pending?.requestID,
          alerted: previous,
          isVisible: visibleConversations.contains(conversation)
        )
      )
      alerted[conversation] = AlertPolicy.alerted(after: action, from: previous)
      await apply(
        action, pending: pending, conversation: conversation,
        previous: previous, name: name
      )
      return action
    }

    private static func apply(
      _ action: AlertPolicy.Action,
      pending: PermissionRequest?,
      conversation: ConversationID,
      previous: PermissionRequestID?,
      name: () -> String?
    ) async {
      func post(_ request: PermissionRequest) async -> Bool {
        await park(
          request: request,
          conversation: conversation,
          sessionName: name()
            ?? String(
              localized: "Work session",
              comment: "Fallback name for an armed session whose conversation has no title yet."
            )
        )
      }
      var posted = true
      switch action {
      case .none:
        break
      case .clear(let id):
        clear(request: id)
      case .post:
        if let pending { posted = await post(pending) } else { posted = false }
      case .replace(let stale, _):
        clear(request: stale)
        if let pending { posted = await post(pending) } else { posted = false }
      }
      let claimed = AlertPolicy.alerted(after: action, from: previous)
      if !posted, alerted[conversation] == claimed {
        alerted[conversation] = nil
      }
    }

    @discardableResult
    static func park(
      request: PermissionRequest,
      conversation: ConversationID,
      sessionName: String
    ) async -> Bool {
      let center = UNUserNotificationCenter.current()
      let category = UNNotificationCategory(
        identifier: categoryPrefix + request.requestID.rawValue,
        actions: request.options.prefix(3).map { option in
          UNNotificationAction(
            identifier: option.id.rawValue,
            title: option.label,
            options: option.kind == .deny ? [.destructive] : []
          )
        },
        intentIdentifiers: [],
        options: []
      )
      registered = registered.filter { $0.identifier != category.identifier }
      registered.insert(category)
      center.setNotificationCategories(registered)

      let showQuestion =
        UserDefaults.standard.object(forKey: SettingsKeys.alertQuestion) as? Bool ?? true
      let content = UNMutableNotificationContent()
      if showQuestion {
        content.title = sessionName
        content.body = request.title
        if let detail = request.detail, !detail.isEmpty {
          content.subtitle = detail
        }
      } else {
        content.title = String(
          localized: "A session is waiting",
          comment: "An alert title when the question is hidden from the alert.")
        content.body = String(
          localized: "Open Whelk to answer it.",
          comment: "An alert body when the question is hidden from the alert.")
      }
      content.categoryIdentifier = category.identifier
      content.userInfo = [
        "conversation": conversation.rawValue,
        "request": request.requestID.rawValue,
      ]
      content.sound = .default
      content.threadIdentifier = conversation.rawValue

      do {
        try await center.add(
          UNNotificationRequest(
            identifier: request.requestID.rawValue, content: content, trigger: nil
          )
        )
        return true
      } catch {
        return false
      }
    }

    static func resignVisible(_ conversation: ConversationID) {
      guard visibleConversations.remove(conversation) != nil else { return }
      postPending(in: conversation)
    }

    private static func postPending(in conversation: ConversationID) {
      guard let environment = repostSource else { return }
      let pending = (try? environment.conversations.liveTurnState(for: conversation))?
        .pendingPermission
      Task {
        await reconcile(
          pending: pending,
          conversation: conversation,
          name: { (try? environment.conversations.conversation(id: conversation))?.title }
        )
      }
    }

    static func isVisible(_ conversation: String?) -> Bool {
      guard let conversation else { return false }
      return visibleConversations.contains(ConversationID(conversation))
    }

    static func clear(request: PermissionRequestID) {
      let center = UNUserNotificationCenter.current()
      center.removeDeliveredNotifications(withIdentifiers: [request.rawValue])
      center.removePendingNotificationRequests(withIdentifiers: [request.rawValue])
      let identifier = categoryPrefix + request.rawValue
      registered = registered.filter { $0.identifier != identifier }
      center.setNotificationCategories(registered)
    }

    static func clearAll(for conversation: ConversationID) async {
      let mine = alerted[conversation]
      let center = UNUserNotificationCenter.current()
      let ids = await center.deliveredNotifications()
        .filter { $0.request.content.threadIdentifier == conversation.rawValue }
        .map(\.request.identifier)

      let claimedSince = alerted[conversation]
      let keep = claimedSince == mine ? nil : claimedSince?.rawValue
      let stale = ids.filter { $0 != keep }
      if claimedSince == mine {
        alerted[conversation] = nil
      }
      guard !stale.isEmpty else { return }
      center.removeDeliveredNotifications(withIdentifiers: stale)
      let dropped = Set(stale.map { categoryPrefix + $0 })
      registered = registered.filter { !dropped.contains($0.identifier) }
      center.setNotificationCategories(registered)
    }

    static func repost(_ request: PermissionRequestID, in conversation: ConversationID) {
      if alerted[conversation] == request {
        alerted[conversation] = nil
      }
      postPending(in: conversation)
    }

    static weak var repostSource: AppEnvironment?

  }
#endif
