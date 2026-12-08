import SwiftUI
import WhelkKit

@Observable
final class SetupState {
  typealias Hub = SetupHub

  enum Approvals: String, CaseIterable, Identifiable {
    case everyAction
    case changesAndCommands
    case readOnlyAutomatic

    var id: String { rawValue }

    init(_ core: SetupApprovals) {
      switch core {
      case .everyAction: self = .everyAction
      case .changesAndCommands: self = .changesAndCommands
      case .readOnlyAutomatic: self = .readOnlyAutomatic
      }
    }

    var core: SetupApprovals {
      switch self {
      case .everyAction: .everyAction
      case .changesAndCommands: .changesAndCommands
      case .readOnlyAutomatic: .readOnlyAutomatic
      }
    }

    static var recommended: Self { Self(setupApprovalsRecommended()) }

    static func saved(in defaults: UserDefaults = .standard) -> Self {
      Self(setupApprovalsFromStored(stored: defaults.string(forKey: SettingsKeys.approvalPolicy)))
    }

    var stored: String { setupApprovalsStored(choice: core) }

    var startingRung: ApprovalRung {
      approvalRungFromWire(wire: setupApprovalsStartingRung(choice: core)) ?? .everyAction
    }

    var label: String {
      switch self {
      case .everyAction:
        String(
          localized: "Approve every action", comment: "Approvals policy: nothing runs unasked.")
      case .changesAndCommands:
        String(
          localized: "Approve file changes and commands",
          comment: "Approvals policy: reading is automatic, writing is not."
        )
      case .readOnlyAutomatic:
        String(
          localized: "Work inside the workspace",
          comment: "Approvals policy: work inside the workspace runs on its own."
        )
      }
    }

    var detail: String {
      switch self {
      case .everyAction:
        String(
          localized: "Every tool call parks and waits, including reading a file.",
          comment: "What the strictest approvals policy does."
        )
      case .changesAndCommands:
        String(
          localized: "Reading is automatic. Writing a file or running a command waits for you.",
          comment: "What the recommended approvals policy does."
        )
      case .readOnlyAutomatic:
        String(
          localized:
            "Reading and editing inside the workspace run on their own. A command, or anything that leaves the workspace, asks first.",
          comment: "What the loosest approvals policy does."
        )
      }
    }
  }

  enum Routing: String, CaseIterable, Identifiable {
    case classifyOnDevice
    case alwaysDefault

    var id: String { rawValue }

    var label: String {
      switch self {
      case .classifyOnDevice:
        String(
          localized: "Classify each message here, and route by rule",
          comment: "Routing: pick a model per message, deciding on the device."
        )
      case .alwaysDefault:
        String(
          localized: "Always use the default model",
          comment: "Routing: every message goes to the default."
        )
      }
    }

    var detail: String {
      switch self {
      case .classifyOnDevice:
        String(
          localized:
            "Classification happens here. No message is sent anywhere to decide where it goes.",
          comment: "What on-device routing does."
        )
      case .alwaysDefault:
        String(
          localized: "Every message goes to the default, whatever it asks.",
          comment: "What default-only routing does."
        )
      }
    }
  }

  var step: SetupStep = .welcome

  init(onDeviceAvailable: Bool = OnDeviceModel.isAvailable) {
    hub = onDeviceAvailable ? .onDevice : nil
  }

  var hub: Hub?
  var hubAddress = ""
  var hubToken = ""
  /// The directory on the server the agent may read and write. Without it a
  /// Whelk Server row answers chat only, and no conversation opens armed.
  var hubWorkspace = ""
  var approvals: Approvals? = .recommended
  var defaultModel = "general"
  var routing: Routing = .classifyOnDevice

  static let welcomeStep = SetupStep.welcome
  static let answerStep = SetupStep.answer
  static let reviewStep = SetupStep.review
  static var stepCount: Int { Int(setupStepCount()) }

  var isFirstStep: Bool { setupStepIsFirst(step: step) }
  var isLastStep: Bool { setupStepIsLast(step: step) }

  var finishesFromAnswerStep: Bool { step == .answer && hub == .onDevice }

  var canAdvance: Bool {
    switch step {
    case .answer: hub != nil && (hub != .cloudKey || credential != nil)
    default: true
    }
  }

  func advance() { step = setupStepAdvance(step: step) }

  func retreat() { step = setupStepRetreat(step: step) }

  struct WrittenServer {
    let name: String
    let url: URL
    let kind: ServerKind
    let dialect: Dialect
    let apiKey: String?
    let workspace: String?
  }

  var workspaceValue: String? {
    let trimmed = hubWorkspace.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  /// The model id the chosen default maps to on a Whelk Server: its own
  /// routes, which the server resolves and fails over. Nil on the direct path,
  /// where the provider's first listed model is the only default there is.
  var defaultModelID: String? {
    guard hub?.serverKind == .whelkHub else { return nil }
    return defaultModel == "code" ? "whelk/code" : "whelk/general"
  }

  var writtenServers: [WrittenServer] {
    switch hub {
    case .some(.onDevice), .none:
      return []
    default:
      guard let written = writtenServer else { return [] }
      return [
        WrittenServer(
          name: writtenServerName, url: written.url, kind: written.kind,
          dialect: written.dialect, apiKey: credential, workspace: workspaceValue)
      ]
    }
  }

  private var writtenServerName: String {
    switch hub {
    case .providerDirect:
      String(
        localized: "A model server you run",
        comment: "Name of the row written for a direct connection to a local runtime.")
    case .cloudKey:
      String(
        localized: "Anthropic (Claude, cloud)",
        comment: "Name of the row written for a badged cloud provider.")
    default:
      ServerKind.whelkHub.displayName
    }
  }

  var summary: [(term: String, detail: String, applied: Bool)] {
    [
      (
        String(localized: "Answers", comment: "Review row label: where answers come from."),
        hubSummary, writesServerRow
      )
    ]
  }

  var savesHubRow: Bool {
    hubURL != nil
  }

  var credential: String? {
    guard let hub, setupHubTakesCredential(hub: hub) else { return nil }
    let trimmed = hubToken.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  var writtenServer: (url: URL, kind: ServerKind, dialect: Dialect)? {
    guard let hub, let kind = hub.serverKind else { return nil }
    let address: URL? =
      if let fixed = setupHubFixedAddress(hub: hub) {
        URL(string: fixed)
      } else {
        URL(userEntered: hubAddress)
      }
    return address.map { ($0, kind, .generic) }
  }

  var hubURL: URL? {
    guard let written = writtenServer, written.kind == .whelkHub else { return nil }
    return written.url
  }

  var writesServerRow: Bool { hub == .onDevice || !writtenServers.isEmpty }

  private var typedAddress: String? {
    let trimmed = hubAddress.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  private var hubSummary: String {
    guard let hub else {
      return String(
        localized: "Not chosen",
        comment: "Review row: this question was left unanswered.")
    }
    switch setupHubSummary(hub: hub) {
    case .onDevice:
      return String(
        localized: "The model on this device",
        comment: "Review row: answers come from this device, with no server."
      )
    case .cloud:
      return String(
        localized: "Anthropic (Claude, cloud)",
        comment: "Review row: a cloud provider reached with a key."
      )
    case .direct:
      return typedAddress
        ?? String(
          localized: "A model server you run",
          comment: "Review row: a direct connection to a local runtime.")
    case .thisMachine:
      return String(
        localized: "Running here", comment: "Review row: the server runs on this machine.")
    case .address:
      return typedAddress
        ?? String(
          localized: "Not set", comment: "Review row: an address was asked for and left empty.")
    }
  }
}

extension SetupHub {
  var needsAddress: Bool { setupHubNeedsAddress(hub: self) }

  var serverKind: ServerKind? { setupHubServerKind(hub: self).flatMap(ServerKind.init(rawValue:)) }

  static func fallbacks(onDeviceAvailable: Bool) -> [SetupHub] {
    setupHubFallbacks(onDeviceAvailable: onDeviceAvailable)
  }

  static func fallback(onDeviceAvailable: Bool) -> SetupHub? {
    fallbacks(onDeviceAvailable: onDeviceAvailable).first
  }

  static var hubChoicesOnThisPlatform: [SetupHub] {
    #if os(macOS)
      [.thisMachine, .discovered, .manual]
    #else
      [.discovered, .manual]
    #endif
  }

  static var defaultForThisPlatform: SetupHub {
    hubChoicesOnThisPlatform.first ?? .discovered
  }
}
